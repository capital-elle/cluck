#include "stream.h"
#include "stream_internal.h"
#include "string_internal.h"

#include <fcntl.h>
#include <gc.h>
#include <unistd.h>

#include <cerrno>
#include <cstdio>
#include <cstring>

namespace
{
using cluck::RuntimeStream;

// The status of not_possible in the operations that signal nothing else.
constexpr uint32_t not_possible = CLU_RT_FIRST_SIGNAL;

// Signal the exception with `status`, which carries only `message`.
uint32_t signal_message(clu_slot *out, uint32_t status, const char *message)
{
    auto *string =
        cluck::new_string(reinterpret_cast<const uint8_t *>(message), std::strlen(message));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return status;
}

// The program is told about the error, so the stream's error flag is cleared: otherwise
// CLU_RT_finish would report it again after a handler ran.
uint32_t signal_io_error(clu_slot *out, uint32_t status, std::FILE *file, int error)
{
    std::clearerr(file);
    return signal_message(out, status, error != 0 ? std::strerror(error) : "I/O error");
}

// Why the program can't write to `stream`, or nullptr if it can.
const char *write_refusal(const RuntimeStream *stream)
{
    if (stream->file == nullptr) {
        return "stream is closed";
    }
    return stream->writable ? nullptr : "stream is not open for writing";
}

bool write_string(std::FILE *file, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const auto size = static_cast<size_t>(string->size);
    return std::fwrite(cluck::string_bytes(string), 1, size, file) == size;
}

// The collector scans static storage, so these pointers keep the streams alive. CLU programs are
// single threaded, so they need no thread-safe initialization, which would bring in C++ unwinding.
RuntimeStream *primary_input = nullptr;
RuntimeStream *primary_output = nullptr;
RuntimeStream *error_output = nullptr;

uint32_t standard_stream(clu_slot *out, RuntimeStream *&stream, std::FILE *file)
{
    if (stream == nullptr) {
        stream = cluck::new_stream(file, file == stdin, file != stdin);
        if (stream == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
    }
    out[0].p = stream;
    return CLU_RT_NORMAL;
}

// End I/O on a standard stream but keep its FILE and descriptor usable, because the runtime
// flushes stdout and reports errors on stderr when the program ends. A pipe's reader sees the end
// of the output. CLU_RT_init_v1 makes sure the lower descriptors are in use, so open gives back
// the one just closed, even at the limit on open files.
int detach_standard_file(std::FILE *file)
{
    int result = file == stdin ? 0 : std::fflush(file);
    int error = errno;
    // Network file systems can report lost output only here.
    if (close(fileno(file)) != 0 && result == 0) {
        result = EOF;
        error = errno;
    }
    open("/dev/null", O_RDWR);
    std::clearerr(file);
    errno = error;
    return result;
}
} // namespace

int cluck::unreported_flush_errors = 0;

RuntimeStream *cluck::new_stream(std::FILE *file, bool readable, bool writable)
{
    auto *stream = static_cast<RuntimeStream *>(GC_MALLOC_ATOMIC(sizeof(RuntimeStream)));
    if (stream == nullptr) {
        return nullptr;
    }
    *stream = {.file = file, .readable = readable, .writable = writable, .flush_error = 0};
    return stream;
}

extern "C" uint32_t CLU_RT_stream_primary_input(clu_slot *out)
{
    return standard_stream(out, primary_input, stdin);
}

extern "C" uint32_t CLU_RT_stream_primary_output(clu_slot *out)
{
    return standard_stream(out, primary_output, stdout);
}

extern "C" uint32_t CLU_RT_stream_error_output(clu_slot *out)
{
    return standard_stream(out, error_output, stderr);
}

extern "C" uint32_t CLU_RT_stream_can_read(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    out[0].b = stream->file != nullptr && stream->readable;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_can_write(clu_slot *out, const void *handle)
{
    out[0].b = write_refusal(static_cast<const RuntimeStream *>(handle)) == nullptr;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_is_closed(clu_slot *out, const void *handle)
{
    out[0].b = static_cast<const RuntimeStream *>(handle)->file == nullptr;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_is_terminal(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    out[0].b = stream->file != nullptr && isatty(fileno(stream->file)) != 0;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_putc(clu_slot *out, void *handle, uint8_t c)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (const char *refusal = write_refusal(stream)) {
        return signal_message(out, not_possible, refusal);
    }
    errno = 0;
    if (std::fputc(c, stream->file) == EOF) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_puts(clu_slot *out, void *handle, const void *string)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (const char *refusal = write_refusal(stream)) {
        return signal_message(out, not_possible, refusal);
    }
    errno = 0;
    if (!write_string(stream->file, string)) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_putl(clu_slot *out, void *handle, const void *string)
{
    const uint32_t status = CLU_RT_stream_puts(out, handle, string);
    return status == CLU_RT_NORMAL ? CLU_RT_stream_putc(out, handle, '\n') : status;
}

extern "C" uint32_t CLU_RT_stream_reset(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (stream->file == nullptr) {
        return signal_message(out, not_possible, "stream is closed");
    }
    // The system moves every write on such a file to its end, so no write can reach the first
    // character. The shell's >> opens standard output this way too.
    if (stream->writable) {
        const int flags = fcntl(fileno(stream->file), F_GETFL);
        if (flags != -1 && (flags & O_APPEND) != 0) {
            return signal_message(out, not_possible, "stream only writes at the end");
        }
    }
    errno = 0;
    if (fseeko(stream->file, 0, SEEK_SET) != 0) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

// flush has no signals, so a failure is left for close or CLU_RT_finish to report. The C library
// may drop the output, so neither of them can count on finding the error again.
extern "C" uint32_t CLU_RT_stream_flush(clu_slot *, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    errno = 0;
    if (write_refusal(stream) != nullptr || std::fflush(stream->file) == 0) {
        return CLU_RT_NORMAL;
    }
    if (stream->flush_error == 0) {
        stream->flush_error = errno != 0 ? errno : EIO;
        ++cluck::unreported_flush_errors;
    }
    std::clearerr(stream->file);
    return CLU_RT_NORMAL;
}

// close has no signals either, but dropping output silently would be worse than the failure that
// any routine may signal.
extern "C" uint32_t CLU_RT_stream_close(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    std::FILE *file = stream->file;
    if (file == nullptr) {
        return CLU_RT_NORMAL;
    }
    stream->file = nullptr;
    const bool standard = file == stdin || file == stdout || file == stderr;
    // The C library can also flush by itself, and then only the error flag shows that it failed.
    int error = std::ferror(file) ? EIO : 0;
    errno = 0;
    if ((standard ? detach_standard_file(file) : std::fclose(file)) != 0) {
        error = errno != 0 ? errno : EIO;
    }
    if (stream->flush_error != 0) {
        error = stream->flush_error;
        --cluck::unreported_flush_errors;
    }
    if (error == 0 || !stream->writable) {
        return CLU_RT_NORMAL;
    }
    char message[256];
    std::snprintf(message, sizeof(message), "output lost closing a stream: %s",
                  std::strerror(error));
    return signal_message(out, CLU_RT_FAILURE, message);
}
