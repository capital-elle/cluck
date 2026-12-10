#include "stream.h"
#include "stream_internal.h"
#include "string_internal.h"

#include <gc.h>

#include <cerrno>
#include <cstdio>
#include <cstring>

namespace
{
constexpr uint32_t puts_not_possible = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t putl_not_possible = CLU_RT_FIRST_SIGNAL;

// The program is told about the failed write, so the stream's error flag is
// cleared: otherwise CLU_RT_finish would report it again after a handler ran.
uint32_t signal_not_possible(clu_slot *out, std::FILE *file, uint32_t status, int error)
{
    std::clearerr(file);
    const char *message = error != 0 ? std::strerror(error) : "write failed";
    auto *string =
        cluck::new_string(reinterpret_cast<const uint8_t *>(message), std::strlen(message));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return status;
}

bool write_string(cluck::RuntimeStream *stream, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const auto size = static_cast<size_t>(string->size);
    errno = 0;
    return std::fwrite(cluck::string_bytes(string), 1, size, stream->file) == size;
}
} // namespace

// The FILE belongs to the C library, not the collector, so a stream holds no pointers it follows.
cluck::RuntimeStream *cluck::new_stream(std::FILE *file)
{
    auto *stream = static_cast<RuntimeStream *>(GC_MALLOC_ATOMIC(sizeof(RuntimeStream)));
    if (stream == nullptr) {
        return nullptr;
    }
    stream->file = file;
    return stream;
}

// The collector scans static storage, so this pointer keeps the stream alive. CLU programs are
// single threaded, so it needs no thread-safe initialization, which would bring in C++ unwinding.
namespace
{
cluck::RuntimeStream *primary_output = nullptr;
} // namespace

extern "C" uint32_t CLU_RT_stream_primary_output(clu_slot *out)
{
    if (primary_output == nullptr) {
        primary_output = cluck::new_stream(stdout);
        if (primary_output == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
    }
    out[0].p = primary_output;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_puts(clu_slot *out, void *handle, const void *string)
{
    auto *stream = static_cast<cluck::RuntimeStream *>(handle);
    if (!write_string(stream, string)) {
        return signal_not_possible(out, stream->file, puts_not_possible, errno);
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_putl(clu_slot *out, void *handle, const void *string)
{
    auto *stream = static_cast<cluck::RuntimeStream *>(handle);
    if (!write_string(stream, string)) {
        return signal_not_possible(out, stream->file, putl_not_possible, errno);
    }
    errno = 0;
    if (std::fputc('\n', stream->file) == EOF) {
        return signal_not_possible(out, stream->file, putl_not_possible, errno);
    }
    return CLU_RT_NORMAL;
}
