#include "date.h"
#include "date_internal.h"
#include "string_internal.h"

#include <cctz/time_zone.h>
#include <dirent.h>
#include <gc.h>
#include <sys/stat.h>

#include <array>
#include <cerrno>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <limits>
#include <new>
#include <optional>
#include <string>
#include <string_view>

namespace
{
// bad_format on creation, overflow on conversion. Both come before unknown_tz.
constexpr uint32_t invalid_date = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t unknown_tz = CLU_RT_FIRST_SIGNAL + 1;

// Gregorian dates and the recurring rules at the end of a zone file repeat every
// 400 years. Keep cctz lookups in range even when a CLU year won't fit in time_t.
constexpr int64_t cycle_start = 2400;
constexpr int64_t cycle_epoch = 13569465600; // 1 January 2400 UTC
constexpr __int128 cycle_seconds = 146097LL * 86400;

uint32_t date_failure(clu_slot *out, std::string_view message)
{
    auto *s = cluck::new_string(reinterpret_cast<const uint8_t *>(message.data()), message.size());
    return s ? cluck::fail(out, s) : cluck::fail_out_of_memory(out);
}

// cctz reports lookup failures explicitly, but allocation inside the library can throw.
template <typename Fn> uint32_t guarded(clu_slot *out, Fn fn) noexcept
{
    try {
        return fn();
    } catch (const std::bad_alloc &) {
        return cluck::fail_out_of_memory(out);
    } catch (...) {
        return date_failure(out, "cannot resolve time zone");
    }
}

struct Zone
{
    cctz::time_zone rules;
    std::string name;
    bool posix = false;
};

std::string_view text(const void *handle)
{
    auto *s = static_cast<const cluck::RuntimeString *>(handle);
    return {reinterpret_cast<const char *>(cluck::string_bytes(s)), static_cast<size_t>(s->size)};
}

struct ZoneEntry
{
    cluck::RuntimeString *name;
    ZoneEntry *next;
};

ZoneEntry *&zone_bucket(std::string_view label)
{
    // The collector scans the static buckets and follows the chains to the strings.
    static std::array<ZoneEntry *, 256> buckets{};
    return buckets[std::hash<std::string_view>{}(label) % buckets.size()];
}

cluck::RuntimeString *find_zone_name(std::string_view label)
{
    for (auto *entry = zone_bucket(label); entry; entry = entry->next) {
        if (text(entry->name) == label) {
            return entry->name;
        }
    }
    return nullptr;
}

cluck::RuntimeString *intern_zone_name(std::string_view label)
{
    if (auto *existing = find_zone_name(label)) {
        return existing;
    }
    auto *name = cluck::new_string(reinterpret_cast<const uint8_t *>(label.data()), label.size());
    if (!name) {
        return nullptr;
    }
    auto *entry = static_cast<ZoneEntry *>(GC_MALLOC(sizeof(ZoneEntry)));
    if (!entry) {
        return nullptr;
    }
    auto &head = zone_bucket(label);
    *entry = {name, head};
    head = entry;
    return name;
}

std::optional<Zone> fixed_zone(std::string_view name)
{
    if (name == "UTC" || name == "Z") {
        return Zone{cctz::utc_time_zone(), "UTC"};
    }
    if ((name.size() != 6 && name.size() != 9) || (name[0] != '+' && name[0] != '-') ||
        name[3] != ':' || (name.size() == 9 && name[6] != ':')) {
        return std::nullopt;
    }
    int seconds = 0;
    for (size_t i = 1; i < name.size(); i += 3) {
        if (name[i] < '0' || name[i] > '9' || name[i + 1] < '0' || name[i + 1] > '9') {
            return std::nullopt;
        }
        const int n = (name[i] - '0') * 10 + name[i + 1] - '0';
        if (n >= (i == 1 ? 24 : 60)) {
            return std::nullopt;
        }
        seconds = seconds * 60 + n;
    }
    if (name.size() == 6) {
        seconds *= 60;
    }
    Zone zone;
    zone.rules = cctz::fixed_time_zone(cctz::seconds(name[0] == '-' ? -seconds : seconds));
    zone.name = seconds == 0 ? "UTC" : name.substr(0, seconds % 60 ? 9 : 6);
    return zone;
}

// stat can accept the wrong case. Check directory entries so aliases keep their own spelling.
bool exact_zone_name(const char *root, std::string_view name)
{
    std::string directory(root);
    for (;;) {
        const auto slash = name.find('/');
        const auto component = name.substr(0, slash);
        auto *dir = opendir(directory.c_str());
        if (!dir) {
            return false;
        }
        bool found = false;
        while (auto *entry = readdir(dir)) {
            if (component == entry->d_name) {
                found = true;
                break;
            }
        }
        closedir(dir);
        if (!found || slash == name.npos) {
            return found;
        }
        directory += '/';
        directory += component;
        name.remove_prefix(slash + 1);
    }
}

std::optional<Zone> named_zone(std::string_view name, bool allow_alias = false)
{
    // cctz also accepts file paths and caches failed lookups indefinitely.
    if (name.empty() || name.size() > 255 || name.front() == '/' || name.back() == '/' ||
        (!allow_alias && name.find('/') == name.npos) || name.find("//") != name.npos ||
        name.starts_with("right/") || name.starts_with("posix/") ||
        name.find_first_not_of(
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_+-/") != name.npos) {
        return std::nullopt;
    }
    const auto *dir = std::getenv("TZDIR");
    const char *root = dir && *dir ? dir : "/usr/share/zoneinfo";
    std::string path = root;
    path += '/';
    path += name;
    struct stat info;
    if (stat(path.c_str(), &info) != 0 || !S_ISREG(info.st_mode)) {
        return std::nullopt;
    }
    if (!find_zone_name(name) && !exact_zone_name(root, name)) {
        return std::nullopt;
    }
    Zone zone;
    if (!cctz::load_time_zone(std::string(name), &zone.rules)) {
        return std::nullopt;
    }
    if (name.find('/') != name.npos) {
        zone.name = name;
    }
    return zone;
}

std::optional<Zone> resolve(std::string_view name, bool allow_alias = false)
{
    if (auto zone = fixed_zone(name)) {
        return zone;
    }
    return named_zone(name, allow_alias);
}

std::optional<Zone> local_zone()
{
    const char *env = std::getenv("TZ");
    std::string_view name = env ? env : "/etc/localtime";
    if (name.starts_with(':')) {
        name.remove_prefix(1);
    }
    if (name.empty() || name == "UTC0" || name == "GMT" || name == "GMT0") {
        return fixed_zone("UTC");
    }
    if (!name.starts_with('/')) {
        if (auto zone = resolve(name, true)) {
            return zone;
        }
        // POSIX rules start with an abbreviation and a required UTC offset.
        // Reject unknown names before libc can silently interpret them as UTC.
        const auto end =
            name.starts_with('<')
                ? name.find('>') + 1
                : name.find_first_not_of("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
        if (end < 3 || end >= name.size()) {
            return std::nullopt;
        }
        auto offset = name.substr(end);
        if (offset.starts_with('+') || offset.starts_with('-')) {
            offset.remove_prefix(1);
        }
        if (offset.empty() || offset.front() < '0' || offset.front() > '9') {
            return std::nullopt;
        }
        tzset();
        Zone zone;
        zone.posix = true;
        return zone;
    }
    char path[PATH_MAX];
    if (realpath(name.data(), path)) {
        std::string_view absolute(path);
        for (std::string_view prefix : {"/zoneinfo/", "/zoneinfo.default/"}) {
            auto pos = absolute.find(prefix);
            if (pos == absolute.npos) {
                continue;
            }
            if (auto zone = named_zone(absolute.substr(pos + prefix.size()))) {
                return zone;
            }
        }
    } else if (!env && errno == ENOENT) {
        return fixed_zone("UTC");
    }
    // /etc/localtime may be a copy rather than a symlink. Capture its offset
    // for this instant instead of exposing a path as a zone identifier.
    Zone zone;
    if (!cctz::load_time_zone(std::string(name), &zone.rules)) {
        return std::nullopt;
    }
    return zone;
}

// Only POSIX TZ rules need libc. Check both DST settings because mktime may
// normalize a gap to a different hour or pick either side of a repeated hour.
std::optional<std::time_t> posix_instant(cctz::civil_second cs)
{
    std::optional<std::time_t> result;
    for (int dst : {0, 1}) {
        std::tm t{};
        t.tm_year = static_cast<int>(cs.year()) - 1900;
        t.tm_mon = cs.month() - 1;
        t.tm_mday = cs.day();
        t.tm_hour = cs.hour();
        t.tm_min = cs.minute();
        t.tm_sec = cs.second();
        t.tm_isdst = dst;
        const auto candidate = std::mktime(&t);
        if (localtime_r(&candidate, &t) &&
            cctz::civil_second(t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min,
                               t.tm_sec) == cs &&
            (!result || candidate < *result)) {
            result = candidate;
        }
    }
    return result;
}

uint32_t project(clu_slot *out, __int128 instant, const Zone &zone)
{
    // No zone can bring an earlier timestamp into year 1. In particular, don't
    // feed a saturated negative time_t from the filesystem into calendar math.
    constexpr int64_t first_day_utc = -62135596800LL;
    if (instant < first_day_utc - 86400) {
        return invalid_date;
    }
    const auto cycles = instant >= cycle_epoch ? (instant - cycle_epoch) / cycle_seconds : 0;
    auto seconds = static_cast<int64_t>(instant - cycles * cycle_seconds);
    auto rules = zone.rules;
    if (zone.posix) {
        const std::time_t time = seconds;
        std::tm local{};
        if (!localtime_r(&time, &local)) {
            return invalid_date;
        }
        rules = cctz::fixed_time_zone(cctz::seconds(local.tm_gmtoff));
    }
    const auto point = cctz::time_point<cctz::seconds>(cctz::seconds(seconds));
    const auto lookup = rules.lookup(point);
    const auto &cs = lookup.cs;
    const auto year = cs.year() + cycles * 400;
    if (year < 1 || year > std::numeric_limits<int64_t>::max()) {
        return invalid_date;
    }
    // An anonymous local zone is stored as a fixed offset. Only named zones
    // retain transition rules when reconstructed from their fields.
    int other_offset = lookup.offset;
    if (zone.name.find('/') != std::string::npos) {
        const auto civil = rules.lookup(cs);
        if (civil.kind == cctz::time_zone::civil_lookup::REPEATED) {
            other_offset = rules.lookup(point == civil.pre ? civil.post : civil.pre).offset;
        }
    }
    std::string_view label = zone.name;
    char offset[16];
    if (label.empty()) {
        const int n = std::abs(lookup.offset);
        std::snprintf(offset, sizeof(offset), "%c%02d:%02d:%02d", lookup.offset < 0 ? '-' : '+',
                      n / 3600, n / 60 % 60, n % 60);
        label = std::string_view(offset, n % 60 ? 9 : 6);
        if (n == 0) {
            label = "UTC";
        }
    }
    auto *zone_name = intern_zone_name(label);
    if (!zone_name) {
        return cluck::fail_out_of_memory(out);
    }
    auto *d = static_cast<cluck::RuntimeDate *>(GC_MALLOC(sizeof(cluck::RuntimeDate)));
    if (!d) {
        return cluck::fail_out_of_memory(out);
    }
    *d = {instant,      static_cast<int64_t>(year),
          cs.month(),   cs.day(),
          cs.hour(),    cs.minute(),
          cs.second(),  lookup.offset,
          other_offset, zone_name};
    out[0].p = d;
    return CLU_RT_NORMAL;
}

uint32_t create(clu_slot *out, int64_t day, int64_t month, int64_t year, int64_t hour,
                int64_t minute, int64_t second, const void *tz, int64_t fold)
{
    if (fold < 0 || fold > 1 || year < 1 || month < 1 || month > 12 || day < 1 || day > 31 ||
        hour < 0 || hour > 23 || minute < 0 || minute > 59 || second < 0 || second > 59) {
        return invalid_date;
    }
    return guarded(out, [&] {
        const auto cycles = year >= cycle_start ? (year - cycle_start) / 400 : 0;
        const cctz::civil_second cs(year - cycles * 400, month, day, hour, minute, second);
        if (cs.day() != day) {
            return invalid_date;
        }
        const auto zone = tz ? resolve(text(tz)) : local_zone();
        if (!zone) {
            return tz ? unknown_tz : date_failure(out, "cannot resolve time zone");
        }
        if (zone->posix) {
            auto instant = posix_instant(cs);
            return instant ? project(out, *instant + cycles * cycle_seconds, *zone) : invalid_date;
        }
        const auto lookup = zone->rules.lookup(cs);
        if (lookup.kind == cctz::time_zone::civil_lookup::SKIPPED ||
            (fold == 1 && lookup.kind != cctz::time_zone::civil_lookup::REPEATED)) {
            return invalid_date;
        }
        const auto point = fold == 0 ? lookup.pre : lookup.post;
        if (zone->rules.lookup(point).cs != cs) {
            return invalid_date;
        }
        return project(out, point.time_since_epoch().count() + cycles * cycle_seconds, *zone);
    });
}

uint32_t convert(clu_slot *out, const void *date, std::string_view name)
{
    return guarded(out, [&] {
        const auto zone = resolve(name);
        if (!zone) {
            return unknown_tz;
        }
        return project(out, static_cast<const cluck::RuntimeDate *>(date)->instant, *zone);
    });
}

uint32_t clock_date(clu_slot *out, bool utc)
{
    return guarded(out, [&] {
        const auto zone = utc ? fixed_zone("UTC") : local_zone();
        if (!zone) {
            return date_failure(out, "cannot resolve time zone");
        }
        timespec now;
        if (clock_gettime(CLOCK_REALTIME, &now) != 0) {
            return date_failure(out, "cannot read system clock");
        }
        auto status = project(out, now.tv_sec, *zone);
        return status == invalid_date ? date_failure(out, "cannot represent system time") : status;
    });
}
} // namespace

uint32_t cluck::local_date(clu_slot *out, std::time_t seconds)
{
    return guarded(out, [&] {
        const auto zone = local_zone();
        return zone ? project(out, seconds, *zone) : invalid_date;
    });
}

extern "C" uint32_t CLU_RT_now(clu_slot *out)
{
    return clock_date(out, false);
}

extern "C" uint32_t CLU_RT_now_utc(clu_slot *out)
{
    return clock_date(out, true);
}

extern "C" uint32_t CLU_RT_date_create(clu_slot *out, int64_t day, int64_t month, int64_t year,
                                       int64_t hour, int64_t minute, int64_t second)
{
    return create(out, day, month, year, hour, minute, second, nullptr, 0);
}

extern "C" uint32_t CLU_RT_date_create_with_tz(clu_slot *out, int64_t day, int64_t month,
                                               int64_t year, int64_t hour, int64_t minute,
                                               int64_t second, const void *tz)
{
    return create(out, day, month, year, hour, minute, second, tz, 0);
}

extern "C" uint32_t CLU_RT_date_create_with_fold(clu_slot *out, int64_t day, int64_t month,
                                                 int64_t year, int64_t hour, int64_t minute,
                                                 int64_t second, const void *tz, int64_t fold)
{
    return create(out, day, month, year, hour, minute, second, tz, fold);
}

extern "C" uint32_t CLU_RT_date_convert_to_tz(clu_slot *out, const void *date, const void *tz)
{
    return convert(out, date, text(tz));
}

extern "C" uint32_t CLU_RT_date_to_utc(clu_slot *out, const void *date)
{
    return convert(out, date, "UTC");
}
