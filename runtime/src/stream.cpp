#include "stream.h"
#include "date_internal.h"
#include "file_name.h"
#include "istream.h"
#include "stream_internal.h"
#include "string_internal.h"
#include "terminal.h"

#include <fcntl.h>
#include <gc.h>
#if defined(__linux__)
#include <stdio_ext.h>
#endif
#include <sys/file.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string_view>

namespace
{
using cluck::RuntimeStream;

// The status of not_possible in the operations that signal nothing else.
constexpr uint32_t not_possible = CLU_RT_FIRST_SIGNAL;
// The input operations signal end_of_file too, which comes first in name order.
constexpr uint32_t end_of_file = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t input_not_possible = CLU_RT_FIRST_SIGNAL + 1;
// The field operations signal negative_field_width too, which also comes first.
constexpr uint32_t negative_field_width = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t field_not_possible = CLU_RT_FIRST_SIGNAL + 1;
constexpr uint32_t no_limit = CLU_RT_FIRST_SIGNAL;
} // namespace

// Signal the exception with `status`, which carries only `message`.
uint32_t cluck::signal_message(clu_slot *out, uint32_t status, const char *message)
{
    auto *string =
        cluck::new_string(reinterpret_cast<const uint8_t *>(message), std::strlen(message));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return status;
}

namespace
{
using cluck::signal_message;

// The program is told about the error, so the stream's error flag is cleared: otherwise
// CLU_RT_finish would report it again after a handler ran.
uint32_t signal_io_error(clu_slot *out, uint32_t status, std::FILE *file, int error)
{
    std::clearerr(file);
    return signal_message(out, status, error != 0 ? std::strerror(error) : "I/O error");
}

std::string_view view(const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    return {reinterpret_cast<const char *>(cluck::string_bytes(string)),
            static_cast<size_t>(string->size)};
}

// Why the program can't write to `stream`, or nullptr if it can.
const char *write_refusal(const RuntimeStream *stream)
{
    if (stream->closed()) {
        return "stream is closed";
    }
    return stream->writable ? nullptr : "stream is not open for writing";
}

const char *read_refusal(const RuntimeStream *stream)
{
    if (stream->closed()) {
        return "stream is closed";
    }
    return stream->readable ? nullptr : "stream is not open for reading";
}

int read_byte(RuntimeStream *stream, bool image = false, const std::string_view *unit = nullptr)
{
    if (stream->terminal) {
        return cluck::terminal_byte(stream, image, unit);
    }
    if (stream->file != nullptr) {
        errno = 0;
        return std::fgetc(stream->file);
    }
    const auto *bytes = cluck::string_bytes(stream->input);
    const auto size = static_cast<size_t>(stream->input->size);
    if (stream->position < size) {
        return bytes[stream->position++];
    }
    if (stream->position == size && size != 0 && bytes[size - 1] != '\n') {
        ++stream->position;
        return '\n';
    }
    return EOF;
}

void unread_byte(RuntimeStream *stream, int c)
{
    if (stream->terminal) {
        --stream->terminal_input->next;
    } else if (stream->file != nullptr) {
        std::ungetc(c, stream->file);
    } else {
        --stream->position;
    }
}

// Report why reading a character gave EOF. `error` is errno after the read.
uint32_t signal_no_input(clu_slot *out, RuntimeStream *stream, int error)
{
    if (stream->terminal) {
        if (!error) {
            return end_of_file;
        }
        return error == ENOMEM ? cluck::fail_out_of_memory(out)
                               : signal_message(out, input_not_possible, std::strerror(error));
    }
    if (stream->file != nullptr && std::ferror(stream->file)) {
        return signal_io_error(out, input_not_possible, stream->file, error);
    }
    return end_of_file;
}

// Read a character without counting the line it may end, so peekc can put it back.
uint32_t read_character(clu_slot *out, RuntimeStream *stream, bool image = false)
{
    if (const char *refusal = read_refusal(stream)) {
        return signal_message(out, input_not_possible, refusal);
    }
    const int c = read_byte(stream, image);
    if (c == EOF) {
        return signal_no_input(out, stream, errno);
    }
    out[0].b = static_cast<uint8_t>(c);
    return CLU_RT_NORMAL;
}

// Read up to the first of `terminators`, or the end of the file. The terminator isn't part of the
// result, and `take_terminator` says whether it is also removed from the stream.
uint32_t read_text(clu_slot *out, RuntimeStream *stream, std::string_view terminators,
                   bool take_terminator, bool unit = false)
{
    if (const char *refusal = read_refusal(stream)) {
        return signal_message(out, input_not_possible, refusal);
    }
    size_t capacity = 56;
    size_t size = 0;
    auto *text = cluck::alloc_string(capacity);
    if (text == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    while (true) {
        const int c = read_byte(stream, false, unit ? &terminators : nullptr);
        if (c == EOF) {
            const auto status = signal_no_input(out, stream, errno);
            if (size == 0 || status != end_of_file) {
                return status;
            }
            break;
        }
        const bool terminates = terminators.find(static_cast<char>(c)) != std::string_view::npos;
        if (terminates && !take_terminator) {
            unread_byte(stream, c);
            break;
        }
        if (c == '\n') {
            ++stream->line;
        }
        if (terminates) {
            break;
        }
        if (size == capacity) {
            capacity *= 2;
            text = static_cast<cluck::RuntimeString *>(
                GC_REALLOC(text, sizeof(cluck::RuntimeString) + capacity));
            if (text == nullptr) {
                return cluck::fail_out_of_memory(out);
            }
        }
        cluck::string_bytes(text)[size++] = static_cast<uint8_t>(c);
    }
    text->size = static_cast<int64_t>(size);
    out[0].p = text;
    return CLU_RT_NORMAL;
}

// Signal no_limit for a `size` that isn't a terminal's, or that the terminal doesn't know.
uint32_t terminal_limit(clu_slot *out, const void *handle, unsigned short winsize::*size)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    winsize terminal{};
    if (stream->file == nullptr || ioctl(fileno(stream->file), TIOCGWINSZ, &terminal) != 0 ||
        terminal.*size == 0) {
        return no_limit;
    }
    out[0].i = terminal.*size;
    return CLU_RT_NORMAL;
}

// Reserve the next bytes of string output. Both the allocation and a future CLU string
// must be able to hold the result.
uint8_t *extend_output(RuntimeStream *stream, uint64_t count)
{
    constexpr uint64_t limit = std::min<uint64_t>(std::numeric_limits<int64_t>::max(),
                                                  SIZE_MAX - sizeof(cluck::RuntimeString));
    if (count > limit - stream->position) {
        return nullptr;
    }
    const size_t end = stream->position + static_cast<size_t>(count);
    if (end > stream->capacity) {
        const uint64_t doubled = 2ULL * stream->capacity;
        const auto capacity = std::max(end, static_cast<size_t>(std::min(limit, doubled)));
        auto *bytes = static_cast<uint8_t *>(GC_REALLOC(stream->output, capacity));
        if (bytes == nullptr) {
            return nullptr;
        }
        stream->output = bytes;
        stream->capacity = capacity;
    }
    auto *start = stream->output + stream->position;
    stream->position = end;
    return start;
}

bool write_file(RuntimeStream *stream, std::string_view text, bool image = false)
{
    // Before 2.42, glibc's fwrite returns the full count even if flushing a line failed.
    return text.empty() || (std::fwrite(text.data(), 1, text.size(), stream->file) == text.size() &&
                            !std::ferror(stream->file) &&
                            (!stream->terminal || cluck::terminal_output(stream, text, image)));
}

uint32_t write_character(clu_slot *out, void *handle, uint8_t c, bool image)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (const char *refusal = write_refusal(stream)) {
        return signal_message(out, not_possible, refusal);
    }
    if (stream->output != nullptr) {
        auto *dest = extend_output(stream, 1);
        if (dest == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        *dest = c;
        return CLU_RT_NORMAL;
    }
    errno = 0;
    if (!write_file(stream, {reinterpret_cast<const char *>(&c), 1}, image)) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

// Write `text`, with enough copies of `pad` after its first `split` characters to fill `width`.
uint32_t put_field(clu_slot *out, void *handle, std::string_view text, int64_t width, char pad,
                   size_t split)
{
    if (width < 0) {
        return negative_field_width;
    }
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (const char *refusal = write_refusal(stream)) {
        return signal_message(out, field_not_possible, refusal);
    }
    if (stream->output != nullptr) {
        const auto size = std::max<uint64_t>(text.size(), width);
        auto *dest = extend_output(stream, size);
        if (dest == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        const size_t padding = size - text.size();
        std::memcpy(dest, text.data(), split);
        std::memset(dest + split, pad, padding);
        std::memcpy(dest + split + padding, text.data() + split, text.size() - split);
        return CLU_RT_NORMAL;
    }
    errno = 0;
    bool written = write_file(stream, text.substr(0, split));
    for (int64_t n = width - static_cast<int64_t>(text.size()); written && n > 0; --n) {
        written = write_file(stream, {&pad, 1});
    }
    if (!written || !write_file(stream, text.substr(split))) {
        return signal_io_error(out, field_not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

// The collector scans static storage, so these pointers keep the streams alive. CLU programs are
// single threaded, so they need no thread-safe initialization, which would bring in C++ unwinding.
RuntimeStream *primary_input = nullptr;
RuntimeStream *primary_output = nullptr;
RuntimeStream *error_output = nullptr;

bool standard_access(std::FILE *file)
{
    const int flags = fcntl(fileno(file), F_GETFL);
    if (flags < 0) {
        return false;
    }
#ifdef O_PATH
    if (flags & O_PATH) {
        return false;
    }
#endif
    const int mode = flags & O_ACCMODE;
    return mode == O_RDWR || mode == (file == stdin ? O_RDONLY : O_WRONLY);
}

uint32_t standard_stream(clu_slot *out, RuntimeStream *&stream, std::FILE *file)
{
    if (file != stderr && !primary_input && !primary_output &&
        cluck::same_terminal(STDIN_FILENO, STDOUT_FILENO) && standard_access(stdin) &&
        standard_access(stdout)) {
        // Terminal input uses read(2), so keep stdout's FILE for buffered writes.
        auto *shared = cluck::new_stream(stdout, true, true);
        if (!shared) {
            return cluck::fail_out_of_memory(out);
        }
        if (shared->terminal_input) {
            shared->terminal_input->fd = STDIN_FILENO;
            primary_input = primary_output = shared;
        }
    }
    if (!stream) {
        const bool allowed = standard_access(file);
        stream = cluck::new_stream(file, file == stdin && allowed, file != stdin && allowed);
        if (!stream) {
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
    const int descriptor = fileno(file);
    int result = file == stdin ? 0 : std::fflush(file);
    int error = errno;
    // Network file systems can report lost output only here.
    if (close(descriptor) != 0 && result == 0) {
        result = EOF;
        error = errno;
    }
    // Without /dev/null, the next file opened would take this number.
    if (open("/dev/null", O_RDWR) != descriptor) {
        std::abort();
    }
    std::clearerr(file);
    errno = error;
    return result;
}
} // namespace

int cluck::unreported_flush_errors = 0;

RuntimeStream *cluck::new_stream(std::FILE *file, bool readable, bool writable)
{
    auto *stream = static_cast<RuntimeStream *>(GC_MALLOC(sizeof(RuntimeStream)));
    if (stream == nullptr) {
        return nullptr;
    }
    *stream = {.file = file,
               .input = nullptr,
               .output = nullptr,
               .position = 0,
               .capacity = 0,
               .path = nullptr,
               .readable = readable,
               .writable = writable,
               .line = 1,
               .flush_error = 0,
               .terminal = nullptr,
               .terminal_input = nullptr,
               .output_buffered = false,
               .next_terminal_stream = nullptr};
    if (file && !attach_terminal(stream)) {
        return nullptr;
    }
    return stream;
}

namespace
{
constexpr std::string_view image_header = "CLUCKIM\1";

uint32_t prepare_image(clu_slot *out, std::FILE *file, bool writing, bool appending)
{
    errno = 0;
    if (!writing) {
        char header[image_header.size()];
        const auto count = std::fread(header, 1, sizeof(header), file);
        if (std::ferror(file)) {
            return signal_io_error(out, not_possible, file, errno);
        }
        // Only decide whether to initialize a new or interrupted append under the writer lock.
        if (count != 0 || !appending) {
            if (std::string_view(header, count) != image_header) {
                return signal_message(out, not_possible, "wrong file type");
            }
            errno = 0;
            if (appending && fseeko(file, 0, SEEK_END) != 0) {
                return signal_io_error(out, not_possible, file, errno);
            }
            return CLU_NORMAL;
        }
    }
    errno = 0;
    if (std::fwrite(image_header.data(), 1, image_header.size(), file) != image_header.size() ||
        std::fflush(file) != 0) {
        return signal_io_error(out, not_possible, file, errno);
    }
    return CLU_NORMAL;
}

uint32_t open_file(clu_slot *out, const void *name, const void *mode, bool image)
{
    const auto access = view(mode);
    const bool reading = access == "read";
    const bool appending = access == "append";
    const bool writing = access == "write";
    if (!reading && !appending && !writing) {
        return signal_message(out, not_possible, "bad access mode");
    }

    CLU_RT_file_name_unparse(out, name);
    const auto requested = view(out[0].p);
    // Allocate the GC objects before opening the file, and wait to truncate until fdopen succeeds,
    // so running out of memory leaves an existing file intact. A file name has no NUL bytes, so
    // with a terminator past its end the string is also a C path.
    auto *stream = cluck::new_stream(nullptr, reading, !reading);
    auto *path_string = cluck::alloc_string(requested.size() + 1);
    if (stream == nullptr || path_string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    auto *path = reinterpret_cast<char *>(cluck::string_bytes(path_string));
    path[requested.copy(path, requested.size())] = '\0';
    path_string->size = static_cast<int64_t>(requested.size());

    int descriptor;
    if (image && appending) {
        descriptor = open(path, O_RDWR | O_CREAT | O_APPEND | O_NONBLOCK | O_CLOEXEC, 0666);
    } else if (reading) {
        descriptor = open(path, O_RDONLY | O_CLOEXEC | (image ? O_NONBLOCK : 0));
    } else if (appending) {
        descriptor = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0666);
    } else {
        descriptor = open(path, O_WRONLY | O_CREAT | O_CLOEXEC | (image ? O_NONBLOCK : 0), 0666);
    }
    if (descriptor == -1) {
        if (errno == ENOMEM) {
            return cluck::fail_out_of_memory(out);
        }
        // The manual gives this message for a file that isn't a text file.
        const char *reason = errno == EISDIR ? "wrong file type" : std::strerror(errno);
        return signal_message(out, not_possible, reason);
    }
    struct stat status;
    if (fstat(descriptor, &status) != 0) {
        const int error = errno;
        close(descriptor);
        return signal_message(out, not_possible, std::strerror(error));
    }
    if (S_ISDIR(status.st_mode) || (image && !S_ISREG(status.st_mode))) {
        close(descriptor);
        return signal_message(out, not_possible, "wrong file type");
    }
    const bool regular = S_ISREG(status.st_mode);
    if (image && !reading && flock(descriptor, LOCK_EX | LOCK_NB) != 0) {
        const int error = errno;
        close(descriptor);
        return signal_message(out, not_possible, std::strerror(error));
    }
    const char *file_mode = reading ? "r" : writing ? "w" : image ? "r+" : "a";
    std::FILE *file = fdopen(descriptor, file_mode);
    if (file == nullptr) {
        const int error = errno;
        close(descriptor);
        if (error == ENOMEM) {
            return cluck::fail_out_of_memory(out);
        }
        return signal_message(out, not_possible, std::strerror(error));
    }
    if (writing && regular && ftruncate(descriptor, 0) != 0) {
        const int error = errno;
        std::fclose(file);
        return signal_message(out, not_possible, std::strerror(error));
    }

    if (image) {
        const auto result = prepare_image(out, file, writing, appending);
        if (result != CLU_NORMAL) {
            std::fclose(file);
            return result;
        }
    }
    // Write at each newline so that streams appending to the same file don't split short lines.
    if (appending && !image && std::setvbuf(file, nullptr, _IOLBF, 0) != 0) {
        std::fclose(file);
        return cluck::fail_out_of_memory(out);
    }
    // Appendix III.4 dates a storage file on append even if there is no subsequent write.
    if (appending && regular) {
        const timespec times[2] = {{0, UTIME_OMIT}, {0, UTIME_NOW}};
        // A writer who doesn't own the file may only set both timestamps to now.
        if (futimens(descriptor, times) != 0 &&
            !(errno == EPERM && futimens(descriptor, nullptr) == 0)) {
            const int error = errno;
            std::fclose(file);
            return signal_message(out, not_possible, std::strerror(error));
        }
    }
    stream->path = path_string;
    stream->file = file;
    if (!cluck::attach_terminal(stream)) {
        std::fclose(file);
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = stream;
    return CLU_RT_NORMAL;
}
} // namespace

extern "C" uint32_t CLU_RT_stream_open(clu_slot *out, const void *name, const void *mode)
{
    return open_file(out, name, mode, false);
}

extern "C" uint32_t CLU_RT_istream_open(clu_slot *out, const void *name, const void *mode)
{
    return open_file(out, name, mode, true);
}

extern "C" uint32_t CLU_RT_istream_get_name(clu_slot *out, const void *handle)
{
    return CLU_RT_file_name_parse(out, static_cast<const RuntimeStream *>(handle)->path);
}

extern "C" uint32_t CLU_RT_istream_empty(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (!stream->file || !stream->readable) {
        out->b = 1;
        return CLU_NORMAL;
    }
    errno = 0;
    int byte = std::fgetc(stream->file);
    if (byte != EOF) {
        std::ungetc(byte, stream->file);
    } else if (std::ferror(stream->file)) {
        return signal_io_error(out, CLU_FAILURE, stream->file, errno);
    }
    out->b = byte == EOF;
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_istream_reset(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (!stream->file) {
        return signal_message(out, not_possible, "stream is closed");
    }
    if (stream->writable) {
        const int flags = fcntl(fileno(stream->file), F_GETFL);
        if (flags == -1) {
            return signal_message(out, not_possible, std::strerror(errno));
        }
        if ((flags & O_APPEND) != 0) {
            return signal_message(out, not_possible, "stream only writes at the end");
        }
    }
    if (stream->image_depth) {
        return signal_message(out, not_possible, "image operation in progress");
    }
    // Seeking flushes pending output, which can raise SIGXFSZ after a failed write.
    if (stream->writable) {
#if defined(__linux__)
        __fpurge(stream->file);
#else
        if (fpurge(stream->file) != 0) {
            return signal_io_error(out, not_possible, stream->file, errno);
        }
#endif
        std::clearerr(stream->file);
    }
    errno = 0;
    if (fseeko(stream->file, image_header.size(), SEEK_SET) != 0 ||
        (stream->writable && ftruncate(fileno(stream->file), image_header.size()) != 0)) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    if (stream->flush_error) {
        stream->flush_error = 0;
        --cluck::unreported_flush_errors;
    }
    return CLU_NORMAL;
}

namespace
{
uint32_t dated_file(clu_slot *out, RuntimeStream *stream, struct stat &info)
{
    if (stream->closed()) {
        return signal_message(out, not_possible, "stream is closed");
    }
    auto *file = stream->file;
    if (file == nullptr) {
        return signal_message(out, not_possible, "string streams have no date");
    }
    if (fstat(fileno(file), &info) != 0) {
        return signal_message(out, not_possible, std::strerror(errno));
    }
    if (!S_ISREG(info.st_mode)) {
        return signal_message(out, not_possible, "stream is not a storage file");
    }
    return CLU_RT_NORMAL;
}
} // namespace

extern "C" uint32_t CLU_RT_stream_get_date(clu_slot *out, void *handle)
{
    struct stat info;
    auto status = dated_file(out, static_cast<RuntimeStream *>(handle), info);
    if (status != CLU_RT_NORMAL) {
        return status;
    }
    status = cluck::local_date(out, info.st_mtime);
    return status == CLU_RT_FIRST_SIGNAL
               ? signal_message(out, not_possible, "cannot represent file date")
               : status;
}

extern "C" uint32_t CLU_RT_stream_set_date(clu_slot *out, void *handle, const void *date)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    struct stat info;
    auto status = dated_file(out, stream, info);
    if (status != CLU_RT_NORMAL) {
        return status;
    }
    timespec times[2] = {{0, UTIME_OMIT}, {0, 0}};
    if (!cluck::file_time(date, times[1].tv_sec)) {
        return signal_message(out, not_possible, "date out of range");
    }
    // Buffered output flushed by close would overwrite the requested time.
    errno = 0;
    if (stream->writable && std::fflush(stream->file) != 0) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    const int descriptor = fileno(stream->file);
    struct stat stored;
    if (futimens(descriptor, times) != 0 || fstat(descriptor, &stored) != 0) {
        return signal_message(out, not_possible, std::strerror(errno));
    }
    // Some filesystems silently clamp a timestamp even when it fits in time_t.
    if (stored.st_mtime != times[1].tv_sec) {
#ifdef __APPLE__
        times[1] = info.st_mtimespec;
#else
        times[1] = info.st_mtim;
#endif
        if (futimens(descriptor, times) != 0) {
            return signal_message(out, not_possible, "cannot restore original file date");
        }
        return signal_message(out, not_possible, "file date was not stored exactly");
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_get_name(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    if (stream->closed()) {
        return signal_message(out, not_possible, "stream is closed");
    }
    if (!stream->path && stream->terminal) {
        if (const char *name = ttyname(fileno(stream->file))) {
            auto *path =
                cluck::new_string(reinterpret_cast<const uint8_t *>(name), std::strlen(name));
            return path ? CLU_RT_file_name_parse(out, path) : cluck::fail_out_of_memory(out);
        }
    }
    if (stream->path == nullptr) {
        return signal_message(out, not_possible, "stream has no file name");
    }
    return CLU_RT_file_name_parse(out, stream->path);
}

extern "C" uint32_t CLU_RT_stream_create_input(clu_slot *out, const void *string)
{
    auto *stream = cluck::new_stream(nullptr, true, false);
    if (stream == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    stream->input = static_cast<const cluck::RuntimeString *>(string);
    out[0].p = stream;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_create_output(clu_slot *out)
{
    auto *stream = cluck::new_stream(nullptr, false, true);
    if (stream == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    stream->capacity = 64;
    stream->output = static_cast<uint8_t *>(GC_MALLOC_ATOMIC(stream->capacity));
    if (stream->output == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = stream;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_get_contents(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    if (stream->output == nullptr) {
        const char *reason = stream->closed() ? "stream is closed" : "not a string output stream";
        return signal_message(out, not_possible, reason);
    }
    auto *copy = cluck::new_string(stream->output, stream->position);
    if (copy == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = copy;
    return CLU_RT_NORMAL;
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
    out[0].b = read_refusal(stream) == nullptr;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_can_write(clu_slot *out, const void *handle)
{
    out[0].b = write_refusal(static_cast<const RuntimeStream *>(handle)) == nullptr;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_is_closed(clu_slot *out, const void *handle)
{
    out[0].b = static_cast<const RuntimeStream *>(handle)->closed();
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_is_terminal(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    out[0].b = stream->terminal != nullptr;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_getc(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    const uint32_t status = read_character(out, stream);
    if (status == CLU_RT_NORMAL && out[0].b == '\n') {
        ++stream->line;
    }
    return status;
}

extern "C" uint32_t CLU_RT_stream_getc_image(clu_slot *out, void *handle)
{
    return read_character(out, static_cast<RuntimeStream *>(handle), true);
}

extern "C" uint32_t CLU_RT_stream_peekc(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    const uint32_t status = read_character(out, stream);
    if (status == CLU_RT_NORMAL) {
        unread_byte(stream, out[0].b);
    }
    return status;
}

// peekc's outcomes, with end_of_file as a result and not_possible renumbered to match.
extern "C" uint32_t CLU_RT_stream_empty(clu_slot *out, void *handle)
{
    const uint32_t status = CLU_RT_stream_peekc(out, handle);
    if (status == CLU_RT_NORMAL || status == end_of_file) {
        out[0].b = status == end_of_file;
        return CLU_RT_NORMAL;
    }
    return status == input_not_possible ? not_possible : status;
}

extern "C" uint32_t CLU_RT_stream_getl(clu_slot *out, void *handle)
{
    return read_text(out, static_cast<RuntimeStream *>(handle), "\n", true);
}

extern "C" uint32_t CLU_RT_stream_gets(clu_slot *out, void *handle, const void *terminators)
{
    return read_text(out, static_cast<RuntimeStream *>(handle), view(terminators), false);
}

extern "C" uint32_t CLU_RT_stream_getbuf(clu_slot *out, void *handle, const void *terminators)
{
    return read_text(out, static_cast<RuntimeStream *>(handle), view(terminators), false, true);
}

extern "C" uint32_t CLU_RT_stream_get_prompt(clu_slot *out, const void *handle)
{
    const auto *terminal = static_cast<const RuntimeStream *>(handle)->terminal;
    out[0].p = terminal && terminal->prompt ? const_cast<cluck::RuntimeString *>(terminal->prompt)
                                            : cluck::alloc_string(0);
    return out[0].p ? CLU_RT_NORMAL : cluck::fail_out_of_memory(out);
}

extern "C" uint32_t CLU_RT_stream_set_prompt(clu_slot *, void *handle, const void *prompt)
{
    cluck::set_terminal_prompt(static_cast<RuntimeStream *>(handle),
                               static_cast<const cluck::RuntimeString *>(prompt));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_get_input_buffered(clu_slot *out, const void *handle)
{
    const auto *input = static_cast<const RuntimeStream *>(handle)->terminal_input;
    out[0].b = input && input->buffered;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_get_output_buffered(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    out[0].b = stream->terminal && stream->output_buffered;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_set_input_buffered(clu_slot *out, void *handle, bool buffered)
{
    auto *input = static_cast<RuntimeStream *>(handle)->terminal_input;
    if (!input) {
        return signal_message(out, not_possible, "stream is not a terminal input");
    }
    input->buffered = buffered;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_set_output_buffered(clu_slot *out, void *handle, bool buffered)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (!stream->terminal || !stream->writable) {
        return signal_message(out, not_possible, "stream is not a terminal output");
    }
    errno = 0;
    if (!buffered && std::fflush(stream->file) != 0) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    stream->output_buffered = buffered;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_putc(clu_slot *out, void *handle, uint8_t c)
{
    return write_character(out, handle, c, false);
}

extern "C" uint32_t CLU_RT_stream_putc_image(clu_slot *out, void *handle, uint8_t c)
{
    return write_character(out, handle, c, true);
}

extern "C" uint32_t CLU_RT_stream_puts(clu_slot *out, void *handle, const void *string)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (const char *refusal = write_refusal(stream)) {
        return signal_message(out, not_possible, refusal);
    }
    const auto text = view(string);
    if (stream->output != nullptr) {
        auto *dest = extend_output(stream, text.size());
        if (dest == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        std::memcpy(dest, text.data(), text.size());
        return CLU_RT_NORMAL;
    }
    errno = 0;
    if (!write_file(stream, text)) {
        return signal_io_error(out, not_possible, stream->file, errno);
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_putl(clu_slot *out, void *handle, const void *string)
{
    const uint32_t status = CLU_RT_stream_puts(out, handle, string);
    return status == CLU_RT_NORMAL ? CLU_RT_stream_putc(out, handle, '\n') : status;
}

extern "C" uint32_t CLU_RT_stream_putzero(clu_slot *out, void *handle, const void *string,
                                          int64_t width)
{
    const auto text = view(string);
    const size_t first = text.find_first_of("0123456789.");
    return put_field(out, handle, text, width, '0',
                     first == std::string_view::npos ? text.size() : first);
}

extern "C" uint32_t CLU_RT_stream_putleft(clu_slot *out, void *handle, const void *string,
                                          int64_t width)
{
    const auto text = view(string);
    return put_field(out, handle, text, width, ' ', text.size());
}

extern "C" uint32_t CLU_RT_stream_putright(clu_slot *out, void *handle, const void *string,
                                           int64_t width)
{
    return put_field(out, handle, view(string), width, ' ', 0);
}

extern "C" uint32_t CLU_RT_stream_putspace(clu_slot *out, void *handle, int64_t width)
{
    return put_field(out, handle, "", width, ' ', 0);
}

// The manual lets get_lineno signal end_of_file but doesn't say when. It gives the line number at
// the end of the file too, as PCLU does, because looking for the end could wait for a terminal.
extern "C" uint32_t CLU_RT_stream_get_lineno(clu_slot *out, const void *handle)
{
    const auto *stream = static_cast<const RuntimeStream *>(handle);
    if (const char *refusal = read_refusal(stream)) {
        return signal_message(out, input_not_possible, refusal);
    }
    out[0].i = stream->line;
    return CLU_RT_NORMAL;
}

// The manual ignores this where files don't store line numbers.
extern "C" uint32_t CLU_RT_stream_set_lineno(clu_slot *out, const void *handle, int64_t)
{
    if (static_cast<const RuntimeStream *>(handle)->closed()) {
        return signal_message(out, not_possible, "stream is closed");
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_stream_get_line_length(clu_slot *out, const void *handle)
{
    return terminal_limit(out, handle, &winsize::ws_col);
}

extern "C" uint32_t CLU_RT_stream_get_page_length(clu_slot *out, const void *handle)
{
    return terminal_limit(out, handle, &winsize::ws_row);
}

extern "C" uint32_t CLU_RT_stream_reset(clu_slot *out, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    if (stream->closed()) {
        return signal_message(out, not_possible, "stream is closed");
    }
    if (stream->file == nullptr) {
        // As in PCLU, reset rewinds string input and empties string output.
        stream->position = 0;
        stream->line = 1;
        return CLU_RT_NORMAL;
    }
    if (stream->terminal) {
        if (auto *input = stream->terminal_input) {
            input->eof = false;
            input->next = input->end = input->draft_end = 0;
            stream->terminal->first = stream->terminal->last = 0;
        }
        std::clearerr(stream->file);
        stream->line = 1;
        return CLU_RT_NORMAL;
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
    stream->line = 1;
    return CLU_RT_NORMAL;
}

// flush has no signals, so a failure is left for close or CLU_RT_finish to report. The C library
// may drop the output, so neither of them can count on finding the error again.
extern "C" uint32_t CLU_RT_stream_flush(clu_slot *, void *handle)
{
    auto *stream = static_cast<RuntimeStream *>(handle);
    errno = 0;
    if (stream->file == nullptr || !stream->writable || std::fflush(stream->file) == 0) {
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
        stream->input = nullptr;
        stream->output = nullptr;
        return CLU_RT_NORMAL;
    }
    if (stream->terminal) {
        cluck::detach_terminal(stream);
    }
    stream->file = nullptr;
    const bool standard = file == stdin || file == stdout || file == stderr;
    // The C library can also flush by itself, and then only the error flag shows that it failed.
    int error = std::ferror(file) ? EIO : 0;
    errno = 0;
    if ((standard ? detach_standard_file(file) : std::fclose(file)) != 0) {
        error = errno != 0 ? errno : EIO;
    }
    if (stream == primary_input && stream == primary_output) {
        detach_standard_file(stdin);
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
