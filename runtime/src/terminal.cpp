#include "terminal.h"
#ifdef __APPLE__
#include "terminal_darwin.h"
#endif
#include "stream_internal.h"
#include "string_internal.h"

#include <fcntl.h>
#include <gc.h>
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <termios.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <climits>
#include <csignal>
#include <cstdint>
#include <cstring>

namespace
{
using cluck::KeyMode;
using cluck::RuntimeStream;
using cluck::Terminal;
using cluck::TerminalInput;

// Input and output normally have different FILEs even when they share one terminal.
RuntimeStream *terminals = nullptr;
// Bound the text retained for redisplay even if output never ends a line.
constexpr size_t redisplay_limit = 4096;
#ifdef __APPLE__
constexpr bool reprocesses_input = true;
#else
constexpr bool reprocesses_input = false;
#endif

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

dev_t terminal_device(int fd)
{
#ifdef TIOCGDEV
    // /dev/tty and the slave it refers to have different device nodes.
    unsigned int device;
    if (ioctl(fd, TIOCGDEV, &device) == 0) {
        return device;
    }
#endif
    struct stat info;
    return fstat(fd, &info) == 0 && S_ISCHR(info.st_mode) ? info.st_rdev : 0;
}

int display_fd(const Terminal *terminal)
{
    for (int fd : {STDOUT_FILENO, STDERR_FILENO}) {
        const int flags = fcntl(fd, F_GETFL);
        if (flags >= 0 && (flags & O_ACCMODE) != O_RDONLY &&
            terminal_device(fd) == terminal->device) {
            return fd;
        }
    }
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        if (s->terminal == terminal) {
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

unsigned char translate_newline(unsigned char byte)
{
    if (byte == '\r' && (original.c_iflag & ICRNL)) {
        return '\n';
    }
    if (byte == '\n' && (original.c_iflag & INLCR)) {
        return '\r';
    }
    return byte;
}

KeyMode key_mode(const termios &mode, bool image)
{
    if (image) {
        return KeyMode::raw;
    }
    if (mode.c_lflag & ECHO) {
        return KeyMode::echoed;
    }
    return reprocesses_input && (mode.c_lflag & ECHONL) ? KeyMode::newline_echoed
                                                        : KeyMode::silent;
}

bool echo_direct(const Terminal *terminal, int fd, std::string_view text)
{
    const auto write_echo = [text](int screen) {
        if (original.c_lflag & ECHO) {
            return echo_input(screen, text);
        }
        for (char byte : text) {
            if (byte == '\n' && !display(screen, "\n")) {
                return false;
            }
        }
        return true;
    };
    const int screen = display_fd(terminal);
    if (screen >= 0 || !reprocesses_input || !(original.c_lflag & ICANON)) {
        return write_echo(screen);
    }

    // Redirected output can leave only a read-only tty. This temporary
    // descriptor is for echo alone, never prompts or redisplay.
    char path[PATH_MAX];
    if (ttyname_r(fd, path, sizeof(path)) == 0) {
        const int echo = open(path, O_WRONLY | O_NOCTTY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
        if (echo >= 0) {
            if (terminal_device(echo) == terminal->device) {
                write_echo(echo);
            }
            close(echo);
        }
    }
    return true;
}

struct Keys
{
    Terminal *terminal;
    int fd;
    bool image;
    bool editing;
    int prefix = 0;
#ifdef __APPLE__
    cluck::darwin::KeyReader reader{};

    bool save_prefix()
    {
        while (prefix > 0) {
            const size_t room = pending_capacity - terminal->last;
            if (!room) {
                errno = EOVERFLOW;
                return false;
            }
            const auto count = read_input(fd, terminal->pending + terminal->last,
                                          std::min<size_t>(room, prefix));
            if (count <= 0) {
                return false;
            }
            terminal->last += count;
            terminal->pending_mode = key_mode(original, false);
            prefix -= count;
        }
        return true;
    }
#endif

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
#ifdef __APPLE__
                if (original.c_lflag & ICANON) {
                    mode.c_lflag |= original.c_lflag & (ECHO | ECHONL);
                }
#endif
            }
        }
        mode.c_cc[VMIN] = 1;
        mode.c_cc[VTIME] = 0;
        if (!change_mode(fd, mode)) {
            return false;
        }
        if ((original.c_lflag & ICANON) && ioctl(fd, FIONREAD, &prefix) != 0) {
            prefix = 0;
        }
#ifdef __APPLE__
        if (!image && editing && (original.c_lflag & ICANON) && reader.needs_handoff(original)) {
            // Replaying a PARMRK prefix expands literal 0xff bytes again.
            terminal->first = terminal->last = 0;
            return save_prefix() && reader.handoff(fd, active, prefix) && save_prefix();
        }
#endif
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
#ifdef __APPLE__
        if (terminal->first < terminal->last) {
            return terminal->last - terminal->first;
        }
#endif
        const size_t limit = prefix > 0 ? std::min<size_t>(prefix, pending_capacity)
                                        : pending_capacity;
#ifdef __APPLE__
        const ssize_t count =
            reader.read_batch(read_input, fd, terminal->pending, limit, prefix, original);
        // Only XNU knows which keys were quoted or typed while stopped. Keep
        // its echo and mappings through the read, then protect the unread tail
        // from replay even when a nonblocking read found no input.
        const int error = errno;
        if (!queued && !image && !editing && (original.c_lflag & ICANON) &&
            (count > 0 || (count < 0 && (error == EAGAIN || error == EWOULDBLOCK))) &&
            reader.needs_handoff(original)) {
            terminal->first = 0;
            terminal->last = count > 0 ? count : 0;
            terminal->pending_mode = key_mode(original, false);
            if (ioctl(fd, FIONREAD, &prefix) != 0 || !save_prefix() ||
                !reader.handoff(fd, active, prefix) || !save_prefix()) {
                return -1;
            }
            if (terminal->last) {
                return terminal->last;
            }
            errno = error;
            return -1;
        }
#else
        const ssize_t count = read_input(fd, terminal->pending, limit);
#endif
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
#ifdef __APPLE__
            if (reader.translate_newlines) {
                auto *bytes = terminal->pending;
                std::transform(bytes, bytes + count, bytes, translate_newline);
            }
#endif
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
            // XNU skips ISTRIP during replay. Only high-bit bytes still need
            // translation in an otherwise processed batch.
            const bool unstripped = reprocesses_input && (original.c_iflag & ISTRIP) &&
                                    (*byte & 0x80);
            if (image || (terminal->pending_mode != KeyMode::raw && !unstripped)) {
                return 1;
            }
            if (original.c_iflag & ISTRIP) {
                *byte &= 0x7f;
            }
            if (*byte == '\r' && (original.c_iflag & IGNCR)) {
                continue;
            }
            *byte = translate_newline(*byte);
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

bool flush_terminal(Terminal *terminal)
{
    int error = 0;
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        errno = 0;
        if (s->terminal == terminal && s->writable && std::fflush(s->file) != 0) {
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
    const int fd = fileno(stream->file);
    if (!reserve(input, 4096) || tcgetattr(fd, &original) != 0) {
        return false;
    }
#ifdef __APPLE__
    // PENDIN is a request to replay the current queue, not a persistent setting.
    if (original.c_lflag & PENDIN) {
        int queued;
        if (ioctl(fd, FIONREAD, &queued) != 0) {
            return false;
        }
        original.c_lflag &= ~PENDIN;
    }
#endif
    std::string_view prompt;
    if (terminal->length) {
        prompt = {terminal->unfinished, terminal->length};
    } else if (terminal->prompt) {
        prompt = {reinterpret_cast<const char *>(cluck::string_bytes(terminal->prompt)),
                  static_cast<size_t>(terminal->prompt->size)};
    }

    const bool canonical = original.c_lflag & ICANON;
    const int screen = direct ? -1 : display_fd(terminal);
    const bool redisplay = screen >= 0 && !prompt.empty() && (original.c_lflag & ECHO);
    const bool pending =
        terminal->first != terminal->last || terminal->queued_mode != KeyMode::none;
    bool editing = !direct && (unit || redisplay || !canonical || pending || resuming);
    const bool probe = !direct && !editing && canonical && terminal->possible_image_prefix;
    bool complete = false;
    if (canonical && !pending && (direct || editing || probe) &&
        !read_queued(fd, input, direct, unit, complete)) {
        return false;
    }
    terminal->possible_image_prefix = false;
    Keys keys{terminal, fd, image, editing || probe};
    if (!complete && !pending && (direct || editing || probe)) {
        if (!keys.begin()) {
            return false;
        }
        if (probe) {
            // With no hidden image bytes, leave quoting and editing to the tty.
            editing = keys.prefix > 0 || terminal->first < terminal->last;
            if (!editing && !cluck::restore_terminal()) {
                return false;
            }
        }
    }
    if (!flush_terminal(terminal)) {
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
        const bool newline_echo = reprocesses_input && (original.c_lflag & ICANON) &&
                                  (original.c_lflag & ECHONL) && input->bytes[0] == '\n' &&
                                  terminal->pending_mode != KeyMode::newline_echoed;
        if (((original.c_lflag & ECHO) || newline_echo) &&
            terminal->pending_mode != KeyMode::echoed &&
            !echo_direct(terminal, fd, {reinterpret_cast<const char *>(input->bytes), 1})) {
            return false;
        }
        if (input->bytes[0] == '\n') {
            terminal->length = 0;
        }
    }
    return true;
}
} // namespace

bool cluck::attach_terminal(RuntimeStream *stream)
{
    const int fd = fileno(stream->file);
    if (!isatty(fd)) {
        return true;
    }
    const dev_t device = terminal_device(fd);
    if (!device) {
        return true;
    }
    if (stream->readable) {
        stream->terminal_input = static_cast<TerminalInput *>(GC_MALLOC(sizeof(TerminalInput)));
        if (!stream->terminal_input) {
            return false;
        }
        *stream->terminal_input = {};
        stream->terminal_input->buffered = true;
    }
    stream->output_buffered = stream->writable && stream->file != stderr;
    for (auto *s = terminals; s; s = s->next_terminal_stream) {
        if (s->terminal->device == device) {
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
        stream->terminal->device = device;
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
    if (changed_fd == fileno(stream->file)) {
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

void cluck::set_terminal_prompt(Terminal *terminal, const RuntimeString *prompt)
{
    if (terminal && display_fd(terminal) >= 0) {
        terminal->prompt = prompt;
    }
}

bool cluck::terminal_output(RuntimeStream *stream, std::string_view text)
{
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
        // FIONREAD triggers XNU's PENDIN processing under the restored settings.
        // Linux instead exposes the unprocessed tail as one canonical record.
        if (result == 0 && terminal && (original.c_lflag & ICANON)) {
            int queued = 0;
            if (ioctl(changed_fd, FIONREAD, &queued) == 0) {
                if (!reprocesses_input && queued > 0) {
                    terminal->queued_mode = key_mode(active, image);
                } else if (reprocesses_input && image && (original.c_iflag & ISTRIP)) {
                    if (queued > 0) {
                        terminal->queued_mode = key_mode(original, false);
                    } else {
                        // A high-bit CR can hide a partial line. Check for it on
                        // refill, but let newly completed canonical records win.
                        terminal->possible_image_prefix = true;
                    }
                }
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
