#include "terminal.h"
#include "stream_internal.h"
#include "string_internal.h"

#include <fcntl.h>
#include <gc.h>
#ifdef __linux__
#include <linux/major.h>
#include <sys/sysmacros.h>
#endif
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <termios.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <csignal>
#include <cstdint>
#include <cstring>

namespace
{
using cluck::KeyMode;
using cluck::RuntimeStream;
using cluck::Terminal;
using cluck::TerminalInput;

// Separately opened streams can share a terminal with the primary stream.
RuntimeStream *terminals = nullptr;
// Bound the text retained for redisplay even if output never ends a line.
constexpr size_t redisplay_limit = 4096;
volatile sig_atomic_t changed_fd = -1;
volatile sig_atomic_t reading = 0;
termios original{};
termios active{};

// While a read owns the terminal, restore it before a default signal action can
// stop or terminate the process. Leave inherited handlers and ignored signals alone.
struct Interrupt
{
    int signal;
    struct sigaction previous;
    bool installed;
};

Interrupt interrupts[] = {{SIGINT, {}, false},
                          {SIGTERM, {}, false},
                          {SIGHUP, {}, false},
                          {SIGQUIT, {}, false},
                          {SIGTSTP, {}, false}};

void interrupted(int signal)
{
    const int error = errno;
    if (changed_fd != -1) {
        tcsetattr(changed_fd, TCSANOW, &original);
    }
    if (signal == SIGTSTP) {
        struct sigaction stop{}, resume{};
        stop.sa_handler = SIG_DFL;
        sigemptyset(&stop.sa_mask);
        sigaction(SIGTSTP, &stop, &resume);
        raise(SIGTSTP);
        sigaction(SIGTSTP, &resume, nullptr);
        if (changed_fd != -1 && reading) {
            tcsetattr(changed_fd, TCSANOW, &active);
        }
    } else {
        raise(signal);
    }
    errno = error;
}

void restore_handlers()
{
    for (auto &entry : interrupts) {
        if (entry.installed) {
            sigaction(entry.signal, &entry.previous, nullptr);
            entry.installed = false;
        }
    }
}

bool change_mode(int fd, const termios &mode)
{
    struct sigaction handler{};
    handler.sa_handler = interrupted;
    sigfillset(&handler.sa_mask);
    // Re-raising TSTP must stop us before we resume the read. Leave TTOU unblocked
    // so a background job cannot change the foreground shell's terminal settings.
    sigdelset(&handler.sa_mask, SIGTSTP);
    sigdelset(&handler.sa_mask, SIGTTOU);
    active = mode;
    for (auto &entry : interrupts) {
        if (sigaction(entry.signal, nullptr, &entry.previous) != 0) {
            restore_handlers();
            return false;
        }
        if (!(entry.previous.sa_flags & SA_SIGINFO) && entry.previous.sa_handler == SIG_DFL) {
            handler.sa_flags = entry.signal == SIGTSTP ? (SA_RESTART | SA_NODEFER) : SA_RESETHAND;
            if (sigaction(entry.signal, &handler, nullptr) != 0) {
                restore_handlers();
                return false;
            }
            entry.installed = true;
        }
    }
    reading = 1;
    changed_fd = fd;
    return tcsetattr(fd, TCSANOW, &mode) == 0;
}

struct TerminalDevice
{
    dev_t filesystem;
    dev_t device;
    unsigned int master;
    bool controlling;
    bool detached_alias = false;

    bool operator==(const TerminalDevice &) const = default;

    bool same_endpoint(const TerminalDevice &other) const
    {
        return !detached_alias && *this != TerminalDevice{} && *this == other;
    }
};

TerminalDevice terminal_device(int fd)
{
    struct stat info;
    if (fstat(fd, &info) != 0 || !S_ISCHR(info.st_mode)) {
        return {};
    }
    TerminalDevice device{info.st_dev, info.st_rdev, 0, false};
#ifdef __linux__
    // Independent devpts instances reuse PTY numbers. Ordinary terminals are
    // identified by their device number wherever the node was created.
    const auto driver = major(info.st_rdev);
    if (driver < UNIX98_PTY_SLAVE_MAJOR ||
        driver >= UNIX98_PTY_SLAVE_MAJOR + UNIX98_PTY_MAJOR_COUNT) {
        device.filesystem = 0;
    }
    // Legacy masters have distinct device numbers and reject TIOCGPTN.
    if (driver == PTY_MASTER_MAJOR) {
        return device;
    }
#endif
    // PTY masters can answer tcgetpgrp even for another session's terminal.
#ifdef TIOCGPTN
    unsigned int number;
    if (ioctl(fd, TIOCGPTN, &number) == 0) {
        device.filesystem = info.st_dev;
        device.master = number + 1;
        return device;
    }
#elif defined(TIOCPTYGNAME)
    char name[128];
    if (ioctl(fd, TIOCPTYGNAME, name) == 0) {
        return device;
    }
#endif
    // Only the controlling terminal can answer this query, including via /dev/tty.
    if (tcgetpgrp(fd) >= 0) {
        return {0, 0, 0, true};
    }
#ifdef __linux__
    if (info.st_rdev == makedev(TTYAUX_MAJOR, 0)) {
        unsigned int endpoint;
        if (ioctl(fd, TIOCGDEV, &endpoint) != 0) {
            return {};
        }
        device.device = endpoint;
        device.detached_alias = true;
    }
#endif
    return device;
}

int display_fd(const RuntimeStream *stream)
{
    const auto device = terminal_device(fileno(stream->file));
    for (int fd : {STDOUT_FILENO, STDERR_FILENO}) {
        const int flags = fcntl(fd, F_GETFL);
        if (flags >= 0 && (flags & O_ACCMODE) != O_RDONLY &&
            device.same_endpoint(terminal_device(fd))) {
            return fd;
        }
    }
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        if (s->terminal == stream->terminal) {
            const int fd = fileno(s->file);
            const int flags = fcntl(fd, F_GETFL);
            if (flags >= 0 && (flags & O_ACCMODE) != O_RDONLY) {
                return fd;
            }
        }
    }
    return -1;
}

bool display(int fd, std::string_view bytes)
{
    if (fd < 0) {
        return true;
    }
    while (!bytes.empty()) {
        const ssize_t count = write(fd, bytes.data(), bytes.size());
        if (count < 0 && errno == EINTR) {
            continue;
        }
        if (count <= 0) {
            if (count == 0) {
                errno = EIO;
            }
            return false;
        }
        bytes.remove_prefix(count);
    }
    return true;
}

ssize_t read_input(int fd, unsigned char *bytes, size_t size)
{
    ssize_t count;
    do {
        count = read(fd, bytes, size);
    } while (count < 0 && errno == EINTR);
    return count;
}

// Display control characters as text so pasted escape sequences cannot run terminal commands.
bool echo_input(int screen, std::string_view bytes)
{
    size_t start = 0;
    for (size_t i = 0; i < bytes.size(); ++i) {
        const unsigned char c = bytes[i];
        if ((c < ' ' && c != '\n' && c != '\t') || c == 127) {
            const char literal[] = {'^', static_cast<char>(c ^ 64)};
            if (!display(screen, bytes.substr(start, i - start)) ||
                !display(screen, {literal, 2})) {
                return false;
            }
            start = i + 1;
        }
    }
    return display(screen, bytes.substr(start));
}

bool reserve(TerminalInput *input, size_t capacity)
{
    if (capacity <= input->capacity) {
        return true;
    }
    auto *bytes = static_cast<unsigned char *>(
        input->bytes == nullptr ? GC_MALLOC_ATOMIC(capacity) : GC_REALLOC(input->bytes, capacity));
    if (bytes == nullptr) {
        errno = ENOMEM;
        return false;
    }
    input->bytes = bytes;
    input->capacity = capacity;
    return true;
}

bool input_ready(int fd)
{
    pollfd ready{fd, POLLIN, 0};
    int result;
    do {
        result = poll(&ready, 1, 0);
    } while (result < 0 && errno == EINTR);
    return result > 0 && (ready.revents & POLLIN);
}

// Complete canonical records must be read before changing modes. On Linux a queued
// EOF would otherwise become a NUL byte, indistinguishable from actual input.
bool read_queued(int fd, TerminalInput *input, bool direct, const std::string_view *unit,
                 bool &complete)
{
    while (input_ready(fd)) {
        if (input->capacity - input->end < 4096 &&
            (input->capacity > SIZE_MAX / 2 || !reserve(input, input->capacity * 2))) {
            errno = ENOMEM;
            return false;
        }
        auto *start = input->bytes + input->end;
        const ssize_t count = read_input(fd, start, direct ? 1 : input->capacity - input->end);
        if (count < 0) {
            return false;
        }
        if (count == 0) {
            input->eof = true;
            complete = true;
            break;
        }
        input->end += count;
        const std::string_view line(reinterpret_cast<const char *>(start), count);
        if (direct || !unit || line.find_first_of(*unit) != std::string_view::npos) {
            complete = true;
            break;
        }
    }
    return true;
}

// Returning to canonical mode would make the kernel present the unedited tail of
// a paste as a completed line. Keep those bytes separate from the edited CLU input.
constexpr size_t pending_capacity = 4096;

KeyMode key_mode(const termios &mode, bool image)
{
    if (image) {
        return KeyMode::raw;
    }
    return mode.c_lflag & ECHO ? KeyMode::echoed : KeyMode::silent;
}

struct Keys
{
    Terminal *terminal;
    int fd;
    bool image;
    bool editing;
    int prefix = 0;

    bool begin()
    {
        terminal->queued_mode = KeyMode::none;
        termios mode = original;
        if (image) {
            cfmakeraw(&mode);
            mode.c_oflag = original.c_oflag;
        } else {
            mode.c_lflag &= ~ICANON;
            if (editing) {
                mode.c_lflag &= ~(ECHO | ECHONL | IEXTEN);
            }
        }
        mode.c_cc[VMIN] = 1;
        mode.c_cc[VTIME] = 0;
        if (!change_mode(fd, mode)) {
            return false;
        }
        // An incomplete canonical line only becomes visible after the mode switch.
        // Sample it before flushing the prompt so new keystrokes get their own echo.
        if ((original.c_lflag & ICANON) && ioctl(fd, FIONREAD, &prefix) != 0) {
            prefix = 0;
        }
        return true;
    }

    ssize_t read_batch()
    {
        // A canonical read stops at the boundary between the saved record and
        // newer lines. Consume that record before switching modes again.
        const bool queued = changed_fd == -1 && (original.c_lflag & ICANON) && input_ready(fd);
        if (!queued && changed_fd == -1 && !begin()) {
            return -1;
        }
        const size_t limit = prefix > 0 ? std::min<size_t>(prefix, pending_capacity)
                                        : pending_capacity;
        const ssize_t count = read_input(fd, terminal->pending, limit);
        if (count < 0) {
            return count;
        }
        terminal->first = 0;
        terminal->last = count;
        if (queued && terminal->queued_mode != KeyMode::none) {
            terminal->pending_mode = terminal->queued_mode;
        } else if (queued || prefix > 0) {
            terminal->pending_mode = key_mode(original, false);
            if (prefix > 0) {
                prefix -= count;
            }
        } else {
            terminal->pending_mode = key_mode(active, image);
        }
        terminal->queued_mode = KeyMode::none;
        return count;
    }

    ssize_t next(unsigned char *byte)
    {
        for (;;) {
            if (terminal->first == terminal->last) {
                const ssize_t count = read_batch();
                if (count <= 0) {
                    return count;
                }
            }
            *byte = terminal->pending[terminal->first++];
            if (image || terminal->pending_mode != KeyMode::raw) {
                return 1;
            }
            // Only the image read requested raw input. Translate its tail on consumption.
            if (original.c_iflag & ISTRIP) {
                *byte &= 0x7f;
            }
            if (*byte == '\r') {
                if (original.c_iflag & IGNCR) {
                    continue;
                }
                if (original.c_iflag & ICRNL) {
                    *byte = '\n';
                }
            } else if (*byte == '\n' && (original.c_iflag & INLCR)) {
                *byte = '\r';
            }
            return 1;
        }
    }
};

// A canonical read commits at each newline. getbuf must let erase reach back across it.
bool edit_unit(RuntimeStream *stream, Keys &keys, int screen, std::string_view prompt,
               std::string_view terminators)
{
    auto *input = stream->terminal_input;
    const bool echo = (original.c_lflag & ECHO) && screen >= 0;
    const auto control = [](unsigned char byte, int index) {
        return original.c_cc[index] != _POSIX_VDISABLE && byte == original.c_cc[index];
    };
    size_t &size = input->end;
    for (;;) {
        unsigned char byte;
        const ssize_t count = keys.next(&byte);
        if (count < 0) {
            return false;
        }
        const bool terminates =
            count && terminators.find(static_cast<char>(byte)) != std::string_view::npos;
        if (count == 0 || (!terminates && control(byte, VEOF))) {
            input->eof = true;
            break;
        }
        if (!terminates && (control(byte, VERASE) || control(byte, VKILL) ||
                            control(byte, VREPRINT) || byte == '\f')) {
            if (control(byte, VERASE) && size != 0) {
                --size;
#ifdef IUTF8
                while ((original.c_iflag & IUTF8) && size && (input->bytes[size] & 0xc0) == 0x80) {
                    --size;
                }
#endif
            } else if (control(byte, VKILL)) {
                while (size && input->bytes[size - 1] != '\n') {
                    --size;
                }
            }
            if (echo && (!display(screen, byte == '\f' ? "\033[2J\033[H" : "\n") ||
                         !display(screen, prompt) ||
                         !echo_input(screen, {reinterpret_cast<char *>(input->bytes), size}))) {
                return false;
            }
            continue;
        }
        if (size == input->capacity && (size > SIZE_MAX / 2 || !reserve(input, size * 2))) {
            errno = ENOMEM;
            return false;
        }
        input->bytes[size++] = byte;
        if (echo && stream->terminal->pending_mode != KeyMode::echoed &&
            !echo_input(screen, {reinterpret_cast<char *>(&byte), 1})) {
            return false;
        }
        if (terminates) {
            break;
        }
    }
    return true;
}

bool flush_terminal(const RuntimeStream *reader)
{
    int error = 0;
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        if (!s->writable) {
            continue;
        }
        if (s->terminal != reader->terminal) {
            // After setsid, /dev/tty still identifies the device but not its devpts
            // filesystem. Flush a possible match without sharing buffers or close.
            const auto input = terminal_device(reader->terminal_input->fd);
            const auto output = terminal_device(fileno(s->file));
            if (!(input.detached_alias || output.detached_alias) || input.device != output.device ||
                input.master || output.master) {
                continue;
            }
        }
        errno = 0;
        if (std::fflush(s->file) != 0) {
            error = errno ? errno : EIO;
            std::clearerr(s->file);
        }
    }
    errno = error;
    return !error;
}

bool refill(RuntimeStream *stream, bool image, const std::string_view *unit)
{
    auto *terminal = stream->terminal;
    auto *input = stream->terminal_input;
    const bool direct = image || !input->buffered;
    const bool resuming = input->next < input->draft_end;
    if (resuming) {
        // A different operation may already have enough input in the unfinished edit.
        const std::string_view draft(reinterpret_cast<char *>(input->bytes + input->next),
                                     input->draft_end - input->next);
        const auto delimiter = direct ? 0 : draft.find_first_of(unit ? *unit : "\n");
        if (delimiter != std::string_view::npos) {
            input->end = input->next + delimiter + 1;
            return true;
        }
        if (input->next) {
            std::memmove(input->bytes, draft.data(), draft.size());
        }
        input->end = draft.size();
    } else {
        input->end = 0;
    }
    input->next = 0;
    input->draft_end = 0;
    const int fd = input->fd;
    if (!reserve(input, 4096) || tcgetattr(fd, &original) != 0) {
        return false;
    }
    std::string_view prompt;
    if (terminal->length) {
        prompt = {terminal->unfinished, terminal->length};
    } else if (terminal->prompt) {
        prompt = {reinterpret_cast<const char *>(cluck::string_bytes(terminal->prompt)),
                  static_cast<size_t>(terminal->prompt->size)};
    }

    const bool canonical = original.c_lflag & ICANON;
    const int screen = direct ? -1 : display_fd(stream);
    const bool redisplay = screen >= 0 && !prompt.empty() && (original.c_lflag & ECHO);
    const bool pending =
        terminal->first != terminal->last || terminal->queued_mode != KeyMode::none;
    const bool editing = !direct && (unit || redisplay || !canonical || pending || resuming);
    bool complete = false;
    if (canonical && !pending && (direct || editing) &&
        !read_queued(fd, input, direct, unit, complete)) {
        return false;
    }
    Keys keys{terminal, fd, image, editing};
    if (!complete && !pending && (direct || editing) && !keys.begin()) {
        return false;
    }
    if (!flush_terminal(stream)) {
        return false;
    }
    if (!direct) {
        if (!resuming && !terminal->length && !display(screen, prompt)) {
            return false;
        }
        terminal->length = 0;
        if (editing && !complete) {
            return edit_unit(stream, keys, screen, prompt, unit ? *unit : "\n");
        }
    }
    if (complete) {
        if (direct && !image && input->end && input->bytes[0] == '\n') {
            terminal->length = 0;
        }
        return true;
    }
    const ssize_t count = direct ? keys.next(input->bytes)
                                 : read_input(fd, input->bytes, input->capacity);
    if (count < 0) {
        return false;
    }
    input->eof = count == 0 || (direct && !image && original.c_cc[VEOF] != _POSIX_VDISABLE &&
                                input->bytes[0] == original.c_cc[VEOF]);
    input->end = input->eof ? 0 : count;
    if (!image && direct && input->end) {
        if ((original.c_lflag & ECHO) && terminal->pending_mode != KeyMode::echoed &&
            !echo_input(display_fd(stream), {reinterpret_cast<char *>(input->bytes), 1})) {
            return false;
        }
        if (input->bytes[0] == '\n') {
            terminal->length = 0;
        }
    }
    return true;
}
} // namespace

bool cluck::same_terminal(int first, int second)
{
    if (!isatty(first) || !isatty(second)) {
        return false;
    }
    const auto device = terminal_device(first);
    return device.same_endpoint(terminal_device(second));
}

bool cluck::attach_terminal(RuntimeStream *stream)
{
    const int fd = fileno(stream->file);
    if (!isatty(fd)) {
        return true;
    }
    const auto device = terminal_device(fd);
    if (device == TerminalDevice{}) {
        return true;
    }
    if (stream->readable) {
        stream->terminal_input = static_cast<TerminalInput *>(GC_MALLOC(sizeof(TerminalInput)));
        if (!stream->terminal_input) {
            return false;
        }
        *stream->terminal_input = {};
        stream->terminal_input->fd = fd;
        stream->terminal_input->buffered = true;
    }
    stream->output_buffered = stream->writable && stream->file != stderr;
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        // A process can acquire its controlling terminal after opening a stream.
        if (device.same_endpoint(terminal_device(fileno(s->file)))) {
            stream->terminal = s->terminal;
            break;
        }
    }
    if (!stream->terminal) {
        stream->terminal = static_cast<Terminal *>(GC_MALLOC(sizeof(Terminal)));
        if (!stream->terminal) {
            return false;
        }
        *stream->terminal = {};
    }
    if (stream->readable && !stream->terminal->pending) {
        stream->terminal->pending =
            static_cast<unsigned char *>(GC_MALLOC_ATOMIC(pending_capacity));
        if (!stream->terminal->pending) {
            return false;
        }
    }
    if (stream->writable && !stream->terminal->unfinished) {
        stream->terminal->unfinished = static_cast<char *>(GC_MALLOC_ATOMIC(redisplay_limit));
        if (!stream->terminal->unfinished) {
            return false;
        }
    }
    stream->next_terminal_stream = terminals;
    terminals = stream;
    return true;
}

void cluck::detach_terminal(RuntimeStream *stream)
{
    if (stream->terminal_input && changed_fd == stream->terminal_input->fd) {
        restore_terminal();
        changed_fd = -1;
    }
    auto **link = &terminals;
    while (*link != stream) {
        link = &(*link)->next_terminal_stream;
    }
    *link = stream->next_terminal_stream;
    stream->next_terminal_stream = nullptr;
    stream->terminal = nullptr;
    stream->terminal_input = nullptr;
}

void cluck::set_terminal_prompt(RuntimeStream *stream, const RuntimeString *prompt)
{
    if (stream->terminal && display_fd(stream) >= 0) {
        stream->terminal->prompt = prompt;
    }
}

bool cluck::terminal_output(RuntimeStream *stream, std::string_view text, bool image)
{
    // Image bytes are data, not text: they neither join nor end the line kept for redisplay.
    if (image) {
        return stream->output_buffered || std::fflush(stream->file) == 0;
    }
    auto *terminal = stream->terminal;
    const auto newline = text.rfind('\n');
    if (newline != std::string_view::npos) {
        terminal->length = 0;
        text.remove_prefix(newline + 1);
    }
    terminal->length +=
        text.copy(terminal->unfinished + terminal->length, redisplay_limit - terminal->length);
    return (stream->output_buffered && newline == std::string_view::npos) ||
           std::fflush(stream->file) == 0;
}

bool cluck::restore_terminal(Terminal *terminal, bool image)
{
    if (changed_fd != -1) {
        // A stop during restoration must not reapply the read mode on SIGCONT.
        reading = 0;
        int result;
        do {
            result = tcsetattr(changed_fd, TCSANOW, &original);
        } while (result != 0 && errno == EINTR);
        const int error = errno;
        // Linux exposes any unread noncanonical tail as one record on restoration.
        // Keep its mode even when another batch is still waiting in user space.
        if (result == 0 && terminal && (original.c_lflag & ICANON)) {
            int queued = 0;
            if (ioctl(changed_fd, FIONREAD, &queued) == 0 && queued > 0) {
                terminal->queued_mode = key_mode(active, image);
            }
        }
        restore_handlers();
        if (result != 0) {
            // A hung-up device must not prevent reads from another terminal.
            if (error == EIO || error == ENXIO || error == ENOTTY || error == EBADF) {
                changed_fd = -1;
            }
            errno = error;
            return false;
        }
        changed_fd = -1;
    }
    return true;
}

int cluck::terminal_byte(RuntimeStream *stream, bool image, const std::string_view *unit)
{
    auto *input = stream->terminal_input;
    if (input->next == input->end) {
        if (input->eof) {
            errno = 0;
            return EOF;
        }
        if (!restore_terminal()) {
            return EOF;
        }
        // Mixing stdio read-ahead with direct reads would strand bytes in the FILE.
        const bool ok = refill(stream, image, unit);
        const int error = errno;
        if (!ok && (error == EAGAIN || error == EWOULDBLOCK)) {
            input->draft_end = input->end;
        }
        if (!restore_terminal(stream->terminal, image)) {
            input->next = input->end = 0;
            if (!ok) {
                errno = error;
            }
            return EOF;
        }
        if (!ok || input->end == 0) {
            input->end = 0;
            errno = ok ? 0 : error;
            return EOF;
        }
    }
    return input->bytes[input->next++];
}
