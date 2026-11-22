#include "stream.h"
#include "stream_internal.h"
#include "string_internal.h"

#include <gc.h>

#include <cstdlib>

namespace
{
[[noreturn]] void stream_failure(const char *message)
{
    std::fprintf(stderr, "CLU stream runtime: %s\n", message);
    std::abort();
}

bool write_string(cluck::RuntimeStream *stream, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const auto size = static_cast<size_t>(string->size);
    return std::fwrite(cluck::string_bytes(string), 1, size, stream->file) == size;
}
} // namespace

// The FILE belongs to the C library, not the collector, so a stream holds no pointers it follows.
cluck::RuntimeStream *cluck::new_stream(std::FILE *file)
{
    auto *stream = static_cast<RuntimeStream *>(GC_MALLOC_ATOMIC(sizeof(RuntimeStream)));
    if (stream == nullptr) {
        stream_failure("stream allocation failed");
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

extern "C" void *CLU_RT_stream_primary_output(void)
{
    if (primary_output == nullptr) {
        primary_output = cluck::new_stream(stdout);
    }
    return primary_output;
}

extern "C" void CLU_RT_stream_puts(void *stream, const void *string)
{
    if (!write_string(static_cast<cluck::RuntimeStream *>(stream), string)) {
        stream_failure("puts: not_possible");
    }
}

extern "C" void CLU_RT_stream_putl(void *handle, const void *string)
{
    auto *stream = static_cast<cluck::RuntimeStream *>(handle);
    if (!write_string(stream, string) || std::fputc('\n', stream->file) == EOF) {
        stream_failure("putl: not_possible");
    }
}
