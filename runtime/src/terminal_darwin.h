#ifndef CLUCK_TERMINAL_DARWIN_H
#define CLUCK_TERMINAL_DARWIN_H

#include <sys/ioctl.h>
#include <termios.h>

#include <algorithm>

namespace cluck::darwin
{
struct KeyReader
{
    bool translate_newlines = false;

    bool needs_handoff(const termios &original)
    {
        translate_newlines = (original.c_iflag & INLCR) && (original.c_iflag & (ICRNL | IGNCR));
        return (original.c_lflag & (ECHO | ECHONL)) || translate_newlines;
    }

    bool handoff(int fd, termios &mode, int &prefix) const
    {
        termios next = mode;
        next.c_lflag &= ~(ECHO | ECHONL);
        // A queued LF may already be CR. Defer IGNCR until consuming fresh input.
        if (translate_newlines) {
            next.c_iflag &= ~(ICRNL | INLCR | IGNCR);
        }
        // XNU clears PENDIN on input or FIONREAD. Only collect stragglers if
        // it is still set. A split burst or input between tcgetattr and
        // FIONREAD can still blur the boundary between processed and raw keys.
        mode = next;
        next.c_lflag |= PENDIN;
        if (tcsetattr(fd, TCSANOW, &next) != 0) {
            return false;
        }
        termios observed{};
        if (tcgetattr(fd, &observed) != 0) {
            return false;
        }
        if (observed.c_lflag & PENDIN) {
            return ioctl(fd, FIONREAD, &prefix) == 0;
        }
        return true;
    }

    template <typename Read>
    ssize_t read_batch(Read read_input, int fd, unsigned char *bytes, size_t limit, int prefix,
                       const termios &original) const
    {
        for (;;) {
            const ssize_t count = read_input(fd, bytes, limit);
            if (count <= 0 || prefix || !translate_newlines || !(original.c_iflag & IGNCR)) {
                return count;
            }
            const auto kept = std::remove(bytes, bytes + count, '\r') - bytes;
            if (kept) {
                return kept;
            }
        }
    }
};
} // namespace cluck::darwin

#endif
