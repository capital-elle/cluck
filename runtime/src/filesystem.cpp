#include "filesystem.h"
#include "file_name.h"
#include "string_internal.h"

#include <pwd.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

namespace
{
constexpr uint32_t file_not_possible = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t set_dir_bad_format = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t set_dir_not_possible = CLU_RT_FIRST_SIGNAL + 1;

uint32_t system_error(clu_slot *out, uint32_t status, int error)
{
    if (error == ENOMEM) {
        return cluck::fail_out_of_memory(out);
    }
    const char *message = std::strerror(error);
    out->p = clu_string_new(message, std::strlen(message));
    return out->p ? status : cluck::fail_out_of_memory(out);
}

uint32_t file_path(clu_slot *out, const void *file, const char **path)
{
    CLU_RT_file_name_unparse(out, file);
    return clu_string_cstr(out, static_cast<const clu_string *>(out->p), path);
}
} // namespace

extern "C" uint32_t CLU_RT_working_dir(clu_slot *out)
{
    for (size_t capacity = 256;; capacity *= 2) {
        auto *dir = cluck::alloc_string(capacity);
        if (!dir) {
            return cluck::fail_out_of_memory(out);
        }
        auto *path = reinterpret_cast<char *>(cluck::string_bytes(dir));
        if (getcwd(path, capacity)) {
            dir->size = static_cast<int64_t>(std::strlen(path));
            out->p = dir;
            return CLU_RT_NORMAL;
        }
        if (errno != ERANGE) {
            return system_error(out, CLU_RT_FAILURE, errno);
        }
        if (capacity > std::numeric_limits<size_t>::max() / 2) {
            return cluck::fail_out_of_memory(out);
        }
    }
}

extern "C" uint32_t CLU_RT_set_working_dir(clu_slot *out, const void *directory)
{
    auto *dir = static_cast<const clu_string *>(directory);
    const size_t size = clu_string_size(dir);
    if (size == 0) {
        return CLU_RT_NORMAL;
    }
    if (std::memchr(clu_string_bytes(dir), 0, size)) {
        return set_dir_bad_format;
    }
    const char *path;
    if (auto status = clu_string_cstr(out, dir, &path); status != CLU_RT_NORMAL) {
        return status;
    }
    return chdir(path) == 0 ? CLU_RT_NORMAL : system_error(out, set_dir_not_possible, errno);
}

extern "C" uint32_t CLU_RT_delete_file(clu_slot *out, const void *file)
{
    const char *path;
    if (auto status = file_path(out, file, &path); status != CLU_RT_NORMAL) {
        return status;
    }
    if (unlink(path) == 0) {
        return CLU_RT_NORMAL;
    }
    if (errno != ENOENT || !*path) {
        return system_error(out, file_not_possible, errno);
    }

    // ENOENT can also mean a missing parent. Only a missing leaf is harmless (§III.8).
    CLU_RT_file_name_get_dir(out, file);
    auto *dir = static_cast<const clu_string *>(out->p);
    if (clu_string_size(dir) == 0) {
        return CLU_RT_NORMAL;
    }
    const char *parent;
    if (auto status = clu_string_cstr(out, dir, &parent); status != CLU_RT_NORMAL) {
        return status;
    }
    struct stat info;
    if (stat(parent, &info) != 0) {
        return system_error(out, file_not_possible, errno);
    }
    return S_ISDIR(info.st_mode) ? CLU_RT_NORMAL : system_error(out, file_not_possible, ENOTDIR);
}

extern "C" uint32_t CLU_RT_rename_file(clu_slot *out, const void *from, const void *to)
{
    const char *source, *destination;
    if (auto status = file_path(out, from, &source); status != CLU_RT_NORMAL) {
        return status;
    }
    if (auto status = file_path(out, to, &destination); status != CLU_RT_NORMAL) {
        return status;
    }
    return std::rename(source, destination) == 0 ? CLU_RT_NORMAL
                                                 : system_error(out, file_not_possible, errno);
}

extern "C" uint32_t CLU_RT_user_name(clu_slot *out)
{
    const auto uid = geteuid();
    const auto *entry = getpwuid(uid);
    const char *name = entry ? entry->pw_name : nullptr;
    if (!name || !*name) {
        name = std::getenv("USER");
    }
    char digits[std::numeric_limits<uid_t>::digits10 + 2];
    if (!name || !*name) {
        std::snprintf(digits, sizeof(digits), "%ju", static_cast<uintmax_t>(uid));
        name = digits;
    }
    out->p = clu_string_new(name, std::strlen(name));
    return out->p ? CLU_RT_NORMAL : cluck::fail_out_of_memory(out);
}
