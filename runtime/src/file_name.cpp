#include "file_name.h"
#include "clu_string.h"
#include "string_internal.h"

#include <fcntl.h>
#include <gc.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cstring>
#include <initializer_list>
#include <limits>
#include <string_view>

namespace
{
using cluck::RuntimeString;
constexpr uint32_t bad_format = CLU_RT_FIRST_SIGNAL;

struct FileName
{
    RuntimeString *path;
    RuntimeString *dir;
    RuntimeString *name;
    RuntimeString *suffix;
    RuntimeString *other;
};

std::string_view view(const void *handle)
{
    auto *s = static_cast<const RuntimeString *>(handle);
    return {reinterpret_cast<const char *>(cluck::string_bytes(s)), static_cast<size_t>(s->size)};
}

RuntimeString *copy_string(std::string_view s)
{
    return cluck::new_string(reinterpret_cast<const uint8_t *>(s.data()), s.size());
}

RuntimeString *join(std::initializer_list<std::string_view> pieces)
{
    size_t size = 0;
    for (auto piece : pieces) {
        if (piece.size() > std::numeric_limits<size_t>::max() - size) {
            return nullptr;
        }
        size += piece.size();
    }
    auto *result = cluck::alloc_string(size);
    if (result == nullptr) {
        return nullptr;
    }
    auto *dest = cluck::string_bytes(result);
    for (auto piece : pieces) {
        if (!piece.empty()) {
            std::memcpy(dest, piece.data(), piece.size());
            dest += piece.size();
        }
    }
    return result;
}

// A trailing run of dots belongs to the current component. Otherwise consume
// one separator, even for a leading dot or the empty suffix in "a..b".
std::string_view take_part(std::string_view &rest)
{
    size_t end = rest.find('.');
    if (end == std::string_view::npos ||
        rest.find_first_not_of('.', end) == std::string_view::npos) {
        auto part = rest;
        rest.remove_prefix(rest.size());
        return part;
    }
    std::string_view part(rest.data(), end);
    rest.remove_prefix(end + 1);
    return part;
}

struct Parts
{
    std::string_view dir, name, suffix, other;
};

Parts split(std::string_view path)
{
    std::string_view dir;
    size_t slash = path.rfind('/');
    if (slash != std::string_view::npos) {
        dir = std::string_view(path.data(), slash == 0 ? 1 : slash);
        path.remove_prefix(slash + 1);
    }
    auto name = take_part(path);
    auto suffix = take_part(path);
    return {dir, name, suffix, path};
}

uint32_t build(clu_slot *out, RuntimeString *path, const Parts *requested = nullptr)
{
    if (path == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    auto *bytes = cluck::string_bytes(path);
    size_t size = 0;
    for (char c : view(path)) {
        if (c != '/' || size == 0 || bytes[size - 1] != '/') {
            bytes[size++] = static_cast<uint8_t>(c);
        }
    }
    path->size = static_cast<int64_t>(size);
    auto parts = split(view(path));
    if (requested && (parts.name != requested->name || parts.suffix != requested->suffix ||
                      parts.other != requested->other)) {
        return bad_format;
    }
    auto *file = static_cast<FileName *>(GC_MALLOC(sizeof(FileName)));
    if (file == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    file->path = path;
    file->dir = copy_string(parts.dir);
    file->name = copy_string(parts.name);
    file->suffix = copy_string(parts.suffix);
    file->other = copy_string(parts.other);
    if (!file->dir || !file->name || !file->suffix || !file->other) {
        return cluck::fail_out_of_memory(out);
    }
    out->p = file;
    return CLU_RT_NORMAL;
}

uint32_t create(clu_slot *out, Parts parts)
{
    auto [dir, name, suffix, other] = parts;
    if (dir.find('\0') != std::string_view::npos) {
        return bad_format;
    }
    for (auto part : {name, suffix, other}) {
        if (part.find('\0') != std::string_view::npos || part.find('/') != std::string_view::npos) {
            return bad_format;
        }
    }
    auto *path =
        join({dir, dir.empty() ? "" : "/", name, suffix.empty() && other.empty() ? "" : ".", suffix,
              other.empty() ? "" : ".", other});
    return build(out, path, &parts);
}

bool is_writable_directory(const char *path)
{
    struct stat info;
    return stat(path, &info) == 0 && S_ISDIR(info.st_mode) &&
           faccessat(AT_FDCWD, path, W_OK | X_OK, AT_EACCESS) == 0;
}
} // namespace

extern "C" uint32_t CLU_RT_file_name_parse(clu_slot *out, const void *path)
{
    if (view(path).find('\0') != std::string_view::npos) {
        return bad_format;
    }
    return build(out, copy_string(view(path)));
}

extern "C" uint32_t CLU_RT_file_name_create(clu_slot *out, const void *dir, const void *name,
                                            const void *suffix, const void *other)
{
    return create(out, {view(dir), view(name), view(suffix), view(other)});
}

extern "C" uint32_t CLU_RT_file_name_make_output(clu_slot *out, const void *handle, const void *ext)
{
    auto *file = static_cast<const FileName *>(handle);
    auto suffix = view(ext);
    if (suffix.find_first_of("./") != std::string_view::npos ||
        suffix.find('\0') != std::string_view::npos) {
        return bad_format;
    }
    const RuntimeString *dir_str = file->dir;
    auto name = view(file->name);
    if (name == "." || name == "..") {
        dir_str = file->path;
        name = "output";
    }
    auto dir = view(dir_str);
    if (!dir.empty()) {
        const char *dir_path;
        if (auto status =
                clu_string_cstr(out, reinterpret_cast<const clu_string *>(dir_str), &dir_path);
            status != CLU_RT_NORMAL) {
            return status;
        }
        if (!is_writable_directory(dir_path)) {
            dir = "";
        }
    }
    return create(out, {dir, name.empty() ? "output" : name, suffix, view(file->other)});
}

extern "C" uint32_t CLU_RT_file_name_make_temp(clu_slot *out, const void *dir, const void *program,
                                               const void *id)
{
    if (view(dir).find('\0') != std::string_view::npos) {
        return bad_format;
    }
    for (auto s : {view(program), view(id)}) {
        if (s.find_first_of("./") != std::string_view::npos ||
            s.find('\0') != std::string_view::npos) {
            return bad_format;
        }
    }
    uint8_t random[16];
    if (getentropy(random, sizeof(random)) != 0) {
        auto *message = copy_string("cannot generate temporary file name");
        return message ? cluck::fail(out, message) : cluck::fail_out_of_memory(out);
    }
    constexpr char hex[] = "0123456789abcdef";
    char digits[32];
    for (size_t i = 0; i < sizeof(random); ++i) {
        digits[2 * i] = hex[random[i] >> 4];
        digits[2 * i + 1] = hex[random[i] & 15];
    }
    auto directory = view(dir);
    auto *path = join({directory, directory.empty() ? "" : "/", "_", view(program), "-", view(id),
                       "-cluck-tmp-", std::string_view(digits, sizeof(digits))});
    return build(out, path);
}

extern "C" uint32_t CLU_RT_file_name_unparse(clu_slot *out, const void *file)
{
    out->p = static_cast<const FileName *>(file)->path;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_file_name_get_dir(clu_slot *out, const void *file)
{
    out->p = static_cast<const FileName *>(file)->dir;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_file_name_get_name(clu_slot *out, const void *file)
{
    out->p = static_cast<const FileName *>(file)->name;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_file_name_get_suffix(clu_slot *out, const void *file)
{
    out->p = static_cast<const FileName *>(file)->suffix;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_file_name_get_other(clu_slot *out, const void *file)
{
    out->p = static_cast<const FileName *>(file)->other;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_file_name_equal(clu_slot *out, const void *a, const void *b)
{
    return CLU_RT_string_equal(out, static_cast<const FileName *>(a)->path,
                               static_cast<const FileName *>(b)->path);
}

extern "C" uint32_t CLU_RT_file_name_copy(clu_slot *out, const void *file)
{
    out->p = const_cast<void *>(file);
    return CLU_RT_NORMAL;
}
