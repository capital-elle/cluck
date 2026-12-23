#include "date.h"
#include "date_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>
#include <time.h>

#include <array>
#include <cstdio>
#include <limits>

namespace
{
using namespace cluck::test;

void *create(int day, int month, int64_t year, int hour, const char *zone)
{
    return normal([&](clu_slot *out) {
               return CLU_RT_date_create_with_tz(out, day, month, year, hour, 30, 0, make(zone));
           })
        .p;
}

void *convert(void *date, const char *zone)
{
    return normal([&](clu_slot *out) { return CLU_RT_date_convert_to_tz(out, date, make(zone)); })
        .p;
}

std::string formatted(void *date)
{
    return text_of(normal([&](clu_slot *out) { return CLU_RT_date_unparse(out, date); }).p);
}

TEST(DateTest, CalendarAndFormatting)
{
    clu_slot out[7]{};
    EXPECT_EQ(CLU_RT_date_create(out, 31, 4, 2026, 0, 0, 0), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_date_create(out, 29, 2, 1900, 0, 0, 0), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_date_create(out, 1, 1, 0, 0, 0, 0), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_date_create(out, 1, 1, 1, 24, 0, 0), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_date_create(out, 1, 1, 1, 0, 0, 60), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(formatted(create(29, 2, 2000, 12, "UTC")), "29 February 2000 12:30:00");
    ASSERT_EQ(CLU_RT_date_create_with_tz(out, 5, 1, 1978, 1, 2, 3, make("Europe/London")), 0u);
    void *d = out[0].p;
    EXPECT_EQ(gc_kind(d), GcKind::Scanned);
    GC_gcollect();
    EXPECT_EQ(formatted(d), "5 January 1978 01:02:03");
    ASSERT_EQ(CLU_RT_date_get_all_with_tz(out, d), 0u);
    const int fields[] = {5, 1, 1978, 1, 2, 3};
    for (int i = 0; i < 6; ++i) {
        EXPECT_EQ(out[i].i, fields[i]);
    }
    EXPECT_EQ(text_of(out[6].p), "Europe/London");
}

TEST(DateTest, RepeatedHourAndMissingHour)
{
    clu_slot out[1]{};
    EXPECT_EQ(CLU_RT_date_create_with_tz(out, 29, 3, 2026, 1, 30, 0, make("Europe/London")),
              CLU_RT_FIRST_SIGNAL);
    auto *first = create(25, 10, 2026, 1, "Europe/London");
    auto *utc = create(25, 10, 2026, 1, "UTC");
    auto *second = convert(utc, "Europe/London");
    EXPECT_EQ(formatted(first), formatted(second));
    EXPECT_EQ(formatted(convert(first, "UTC")), "25 October 2026 00:30:00");
    EXPECT_TRUE(normal_bool([&](auto *o) { return CLU_RT_date_lt(o, first, second); }));
    EXPECT_FALSE(normal_bool([&](auto *o) { return CLU_RT_date_equal(o, first, second); }));
    EXPECT_TRUE(normal_bool([&](auto *o) { return CLU_RT_date_same_instant(o, utc, second); }));
    EXPECT_FALSE(normal_bool([&](auto *o) { return CLU_RT_date_le(o, utc, second); }));
    EXPECT_FALSE(normal_bool([&](auto *o) { return CLU_RT_date_ge(o, utc, second); }));
}

TEST(DateTest, FoldSelectsTheOtherInstantWithoutChangingTheWallClock)
{
    auto *first = create(5, 4, 2026, 1, "Australia/Lord_Howe");
    auto *second = normal([&](auto *out) { return CLU_RT_date_later(out, first); }).p;
    EXPECT_EQ(formatted(first), formatted(second));
    EXPECT_EQ(formatted(convert(first, "UTC")), "4 April 2026 14:30:00");
    EXPECT_EQ(formatted(convert(second, "UTC")), "4 April 2026 15:00:00");
    EXPECT_TRUE(normal_bool([&](auto *out) { return CLU_RT_date_is_ambiguous(out, first); }));
    EXPECT_TRUE(normal_bool([&](auto *out) { return CLU_RT_date_is_ambiguous(out, second); }));
    EXPECT_EQ(normal([&](auto *out) { return CLU_RT_date_get_fold(out, first); }).i, 0);
    EXPECT_EQ(normal([&](auto *out) { return CLU_RT_date_get_fold(out, second); }).i, 1);
    auto *back = normal([&](auto *out) { return CLU_RT_date_earlier(out, second); }).p;
    EXPECT_TRUE(normal_bool([&](auto *out) { return CLU_RT_date_equal(out, back, first); }));

    clu_slot fields[8]{};
    ASSERT_EQ(CLU_RT_date_get_all_with_fold(fields, second), CLU_RT_NORMAL);
    EXPECT_EQ(text_of(fields[6].p), "Australia/Lord_Howe");
    EXPECT_EQ(fields[7].i, 1);
    auto *rebuilt = normal([&](auto *out) {
                        return CLU_RT_date_create_with_fold(out, fields[0].i, fields[1].i,
                                                            fields[2].i, fields[3].i, fields[4].i,
                                                            fields[5].i, fields[6].p, fields[7].i);
                    }).p;
    EXPECT_TRUE(normal_bool([&](auto *out) { return CLU_RT_date_equal(out, rebuilt, second); }));
}

TEST(DateTest, OnlyRepeatedTimesHaveASecondOccurrence)
{
    for (auto *zone : {"UTC", "+01:00", "Europe/London"}) {
        auto *d = create(1, 7, 2026, 12, zone);
        EXPECT_FALSE(normal_bool([&](auto *out) { return CLU_RT_date_is_ambiguous(out, d); }));
        EXPECT_EQ(normal([&](auto *out) { return CLU_RT_date_get_fold(out, d); }).i, 0);
        EXPECT_EQ(normal([&](auto *out) { return CLU_RT_date_earlier(out, d); }).p, d);
        EXPECT_EQ(normal([&](auto *out) { return CLU_RT_date_later(out, d); }).p, d);
        clu_slot out[1]{};
        EXPECT_EQ(CLU_RT_date_create_with_fold(out, 1, 7, 2026, 12, 30, 0, make(zone), 1),
                  CLU_RT_FIRST_SIGNAL);
    }
}

TEST(DateTest, DatesShareNormalizedZoneNames)
{
    auto zone_of = [](void *d) {
        return normal([&](auto *out) { return CLU_RT_date_get_tz(out, d); }).p;
    };
    auto *winter = create(1, 1, 2026, 12, "Europe/London");
    auto *london = zone_of(winter);
    EXPECT_EQ(gc_kind(london), GcKind::PointerFree);
    auto *utc = zone_of(normal(CLU_RT_now_utc).p);
    EXPECT_NE(london, utc);

    auto *summer = create(1, 7, 2026, 12, "Europe/London");
    EXPECT_EQ(zone_of(summer), london);
    EXPECT_EQ(zone_of(convert(winter, "Z")), utc);
    EXPECT_EQ(zone_of(convert(winter, "-00:00")), utc);
    EXPECT_EQ(zone_of(convert(winter, "+05:45")), zone_of(convert(summer, "+05:45:00")));
    clu_slot out[7]{};
    ASSERT_EQ(CLU_RT_date_get_all_with_tz(out, convert(summer, "Europe/London")), CLU_RT_NORMAL);
    EXPECT_EQ(out[6].p, london);
    EXPECT_EQ(text_of(london), "Europe/London");
}

TEST(DateTest, InternedOffsetsSurviveCollisionsAndCollection)
{
    // Force collisions without keeping the strings alive on the test's stack.
    std::array<GC_hidden_pointer, 512> addresses;
    auto offset_name = [](unsigned minutes) {
        char label[16];
        std::snprintf(label, sizeof(label), "+%02u:%02u", minutes / 60, minutes % 60);
        auto *d = create(1, 1, 2026, 12, label);
        auto *zone = normal([&](auto *out) { return CLU_RT_date_get_tz(out, d); }).p;
        EXPECT_EQ(text_of(zone), label);
        return GC_HIDE_POINTER(zone);
    };
    for (unsigned i = 0; i < addresses.size(); ++i) {
        addresses[i] = offset_name(i + 1);
    }
    GC_gcollect();
    for (unsigned i = 0; i < addresses.size(); ++i) {
        EXPECT_EQ(offset_name(i + 1), addresses[i]);
    }
}

TEST(DateTest, OffsetsAndZoneNames)
{
    void *d = create(1, 1, 2026, 0, "+05:45");
    auto *same = convert(d, "+05:45:00");
    EXPECT_TRUE(normal_bool([&](auto *o) { return CLU_RT_date_equal(o, d, same); }));
    EXPECT_EQ(formatted(convert(d, "Z")), "31 December 2025 18:45:00");
    EXPECT_EQ(formatted(convert(d, "Australia/Sydney")), "1 January 2026 05:45:00");
    for (const char *zone : {"", "/etc/localtime", "../UTC", "Europe//London", "Mars/Olympus",
                             "europe/London", "Europe/london", "America/argentina/Buenos_Aires",
                             "BST", "+24:00", "-01:60", "right/UTC", "libc:localtime"}) {
        SCOPED_TRACE(zone);
        clu_slot out[1]{};
        EXPECT_EQ(CLU_RT_date_convert_to_tz(out, d, make(zone)), CLU_RT_FIRST_SIGNAL + 1);
    }
    clu_slot out[1]{};
    EXPECT_EQ(CLU_RT_date_convert_to_tz(out, d, make(std::string("Europe/London\0x", 15))),
              CLU_RT_FIRST_SIGNAL + 1);
}

TEST(DateTest, ClocksReportInstantsInTheCurrentRange)
{
    timespec before{}, after{};
    ASSERT_EQ(clock_gettime(CLOCK_REALTIME, &before), 0);
    auto *local = normal(CLU_RT_now).p;
    auto *utc = normal(CLU_RT_now_utc).p;
    ASSERT_EQ(clock_gettime(CLOCK_REALTIME, &after), 0);
    for (auto *d : {local, utc}) {
        std::time_t seconds;
        ASSERT_TRUE(cluck::file_time(d, seconds));
        EXPECT_GE(seconds, before.tv_sec);
        EXPECT_LE(seconds, after.tv_sec);
    }
    EXPECT_EQ(text_of(normal([&](auto *out) { return CLU_RT_date_get_tz(out, utc); }).p), "UTC");
}

TEST(DateTest, EntirePositiveYearRange)
{
    clu_slot out[1]{};
    auto *early = create(1, 1, 1, 0, "+01:00");
    EXPECT_EQ(CLU_RT_date_to_utc(out, early), CLU_RT_FIRST_SIGNAL);
    constexpr auto last = std::numeric_limits<int64_t>::max();
    auto *late = create(31, 12, last, 23, "UTC");
    EXPECT_EQ(CLU_RT_date_convert_to_tz(out, late, make("+01:00")), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(formatted(convert(late, "-05:00")), "31 December 9223372036854775807 18:30:00");
    EXPECT_EQ(formatted(convert(create(1, 7, last, 1, "Europe/London"), "UTC")),
              "1 July 9223372036854775807 00:30:00");
    EXPECT_EQ(formatted(convert(create(1, 1, 2800, 0, "+01:00"), "UTC")),
              "31 December 2799 23:30:00");
}
} // namespace
