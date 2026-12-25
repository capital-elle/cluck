#include "file_name.h"
#include "stream_internal.h"
#include "stream.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#ifdef __APPLE__
#include <dlfcn.h>
#endif
#include <fcntl.h>
#include <poll.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

#include <csignal>
#include <cstdlib>
#include <string>
#include <string_view>
#include <thread>
#include <utility>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
#ifdef CLUCK_WRAP_TCSETATTR
int paste_master = -1;
std::string_view paste;
enum class PasteAt { restore, entry, mute, after_mute, before_mapping, live, final_restore, stop };
PasteAt paste_at = PasteAt::restore;
#endif

class TerminalTest : public testing::Test
{
  protected:
    int master = -1;
    int slave = -1;
    void *input = nullptr;
    void *output = nullptr;
    termios initial{};

    void SetUp() override
    {
        master = posix_openpt(O_RDWR | O_NOCTTY);
        ASSERT_NE(master, -1);
        ASSERT_EQ(grantpt(master), 0);
        ASSERT_EQ(unlockpt(master), 0);
        slave = open(ptsname(master), O_RDWR | O_NOCTTY);
        ASSERT_NE(slave, -1);
        ASSERT_EQ(tcgetattr(slave, &initial), 0);
        initial.c_lflag |= ICANON;
        initial.c_lflag &= ~(ECHO | ECHONL);
        initial.c_oflag |= OPOST | ONLCR;
        initial.c_cc[VERASE] = 127;
        initial.c_cc[VEOF] = 4;
        ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
        input = cluck::new_stream(fdopen(slave, "r"), true, false);
        output = cluck::new_stream(fdopen(dup(slave), "w"), false, true);
    }

    void TearDown() override
    {
#ifdef CLUCK_WRAP_TCSETATTR
        paste_master = -1;
        paste_at = PasteAt::restore;
#endif
        clu_slot out{};
        if (input) {
            EXPECT_EQ(CLU_RT_stream_close(&out, input), 0u);
        }
        if (output) {
            EXPECT_EQ(CLU_RT_stream_close(&out, output), 0u);
        }
        close(master);
    }

    void send(const std::string &bytes)
    {
        ASSERT_EQ(write(master, bytes.data(), bytes.size()), static_cast<ssize_t>(bytes.size()));
    }

    void expect_output(const std::string &expected)
    {
        std::string actual;
        pollfd fd{master, POLLIN, 0};
        while (actual.size() < expected.size() && poll(&fd, 1, 1000) == 1) {
            char bytes[128];
            const auto count = read(master, bytes, sizeof(bytes));
            if (count <= 0) {
                break;
            }
            actual.append(bytes, count);
        }
        EXPECT_EQ(actual, expected);
    }

    void expect_quiet()
    {
        pollfd fd{master, POLLIN, 0};
        EXPECT_EQ(poll(&fd, 1, 0), 0);
    }

    void expect_restored()
    {
        termios after{};
        ASSERT_EQ(tcgetattr(slave, &after), 0);
#ifdef PENDIN
        // XNU sets this state bit when TCSANOW restores canonical mode.
        after.c_lflag &= ~PENDIN;
#endif
        EXPECT_EQ(after.c_lflag, initial.c_lflag);
        EXPECT_EQ(after.c_iflag, initial.c_iflag);
        EXPECT_EQ(after.c_oflag, initial.c_oflag);
        EXPECT_EQ(after.c_cc[VMIN], initial.c_cc[VMIN]);
        EXPECT_EQ(after.c_cc[VTIME], initial.c_cc[VTIME]);
    }
};

TEST_F(TerminalTest, PromptsOnlyOnRefillAndFlushesAnUnfinishedLineInstead)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_get_prompt(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "");
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("> ")), 0u);
    ASSERT_EQ(CLU_RT_stream_get_prompt(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "> ");
    send(std::string("ax") + static_cast<char>(initial.c_cc[VERASE]) + "b\nnext\nlast\n");
    ASSERT_EQ(CLU_RT_stream_peekc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    expect_output("> ");
    ASSERT_EQ(CLU_RT_stream_reset(&out, output), 0u);
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "b");
    expect_quiet();

    ASSERT_EQ(CLU_RT_stream_putleft(&out, output, make("name"), 5), 0u);
    expect_quiet();
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "next");
    expect_output("name ");
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "last");
    expect_output("> ");
}

TEST_F(TerminalTest, TerminalNameComesFromTheDevice)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_get_name(&out, input), 0u);
    ASSERT_EQ(CLU_RT_file_name_unparse(&out, out.p), 0u);
    EXPECT_EQ(text_of(out.p), ttyname(slave));
}

TEST_F(TerminalTest, InterruptRestoresTheTerminalBeforeTerminating)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    const auto *delimiter = make(";");
    const pid_t child = fork();
    ASSERT_GE(child, 0);
    if (child == 0) {
        signal(SIGINT, SIG_DFL);
        alarm(4);
        CLU_RT_stream_getbuf(&out, input, delimiter);
        _exit(1);
    }
    expect_output("?");
    EXPECT_EQ(kill(child, SIGINT), 0);
    int status = 0;
    ASSERT_EQ(waitpid(child, &status, 0), child);
    ASSERT_TRUE(WIFSIGNALED(status));
    EXPECT_EQ(WTERMSIG(status), SIGINT);
    expect_restored();
}

TEST_F(TerminalTest, HangupDuringReadDoesNotPoisonAnotherTerminal)
{
    const int peer = posix_openpt(O_RDWR | O_NOCTTY);
    ASSERT_NE(peer, -1);
    ASSERT_EQ(grantpt(peer), 0);
    ASSERT_EQ(unlockpt(peer), 0);
    auto *other = cluck::new_stream(std::fopen(ptsname(peer), "r"), true, false);

    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        close(master);
    });
    EXPECT_NE(CLU_RT_stream_getbuf(&out, input, make(";")), 0u);
    user.join();
    master = -1;
    ASSERT_EQ(write(peer, "ok\n", 3), 3);
    ASSERT_EQ(CLU_RT_stream_getl(&out, other), 0u);
    EXPECT_EQ(text_of(out.p), "ok");
    EXPECT_EQ(CLU_RT_stream_close(&out, other), 0u);
    close(peer);
}

TEST_F(TerminalTest, EndOfFileSticksToOneReaderUntilReset)
{
    auto *other = cluck::new_stream(fdopen(dup(slave), "r"), true, false);
    clu_slot out{};
    send(std::string(1, initial.c_cc[VEOF]));
    EXPECT_EQ(CLU_RT_stream_getc(&out, input), 2u);
    send("other\nagain\n");
    ASSERT_EQ(CLU_RT_stream_getl(&out, other), 0u);
    EXPECT_EQ(text_of(out.p), "other");
    EXPECT_EQ(CLU_RT_stream_close(&out, other), 0u);
    EXPECT_EQ(CLU_RT_stream_getc_image(&out, input), 2u);
    ASSERT_EQ(CLU_RT_stream_reset(&out, input), 0u);
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "again");
}

TEST_F(TerminalTest, PastedLinesKeepTheirEditingKeysAndEofAcrossModeChanges)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send("one\ntx\177wo\n\004");
    });
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "one");
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    ASSERT_EQ(text_of(out.p), "two");
    EXPECT_EQ(CLU_RT_stream_getl(&out, input), 2u);
    expect_restored();
}

#ifdef CLUCK_WRAP_TCSETATTR
// Inject keystrokes on a specific side of a terminal mode change.
#ifdef __APPLE__
const auto real_tcsetattr =
    reinterpret_cast<decltype(&tcsetattr)>(dlsym(RTLD_NEXT, "tcsetattr"));
extern "C" int tcsetattr(int fd, int action, const termios *mode)
{
    if (!real_tcsetattr) {
        std::abort();
    }
#else
extern "C" int __real_tcsetattr(int, int, const termios *);
extern "C" int __wrap_tcsetattr(int fd, int action, const termios *mode)
{
    const auto real_tcsetattr = __real_tcsetattr;
#endif
    const bool canonical = mode->c_lflag & ICANON;
#ifdef __APPLE__
    if (paste_at == PasteAt::stop && !canonical && !(mode->c_lflag & ECHO)) {
        const int peer = std::exchange(paste_master, -1);
        paste_at = PasteAt::restore;
        const int result = real_tcsetattr(fd, action, mode);
        raise(SIGTSTP);
        if (write(peer, "k", 1) != 1) {
            _exit(2);
        }
        return result;
    }
#endif
    const bool live = paste_at == PasteAt::live && !(mode->c_iflag & (ICRNL | INLCR));
    const bool muted = paste_at == PasteAt::after_mute && !(mode->c_lflag & ECHO);
    const bool mapping = paste_at == PasteAt::before_mapping && !(mode->c_iflag & (ICRNL | INLCR));
    const bool entering = (paste_at == PasteAt::entry || live || muted) && !canonical;
    const bool muting = paste_at == PasteAt::mute && !(mode->c_lflag & ECHO);
    const bool final_restore = paste_at == PasteAt::final_restore;
    const bool restoring = canonical && (paste_at == PasteAt::restore ||
                                         (final_restore && (mode->c_lflag & ECHO)));
    const int result = entering ? real_tcsetattr(fd, action, mode) : 0;
    if (paste_master != -1 && (entering || muting || mapping || restoring)) {
        paste_at = PasteAt::restore;
        EXPECT_EQ(write(paste_master, paste.data(), paste.size()),
                  static_cast<ssize_t>(paste.size()));
        paste_master = -1;
        if (!final_restore) {
            pollfd ready{fd, POLLIN, 0};
            EXPECT_EQ(poll(&ready, 1, 1000), 1);
        }
    }
    return entering ? result : real_tcsetattr(fd, action, mode);
}

#ifdef __APPLE__
TEST_F(TerminalTest, UnbufferedNewlineEchoLeavesOtherKeysSilent)
{
    initial.c_lflag |= ECHONL;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x\n");
    });
    for (char expected : {'x', '\n'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    user.join();
    expect_output("\r\n");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, UnbufferedReadDoesNotRepeatReplayedNewlineEcho)
{
    initial.c_lflag |= ECHONL;
    initial.c_iflag |= ISTRIP;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x");
    });
    paste = "a\n";
    paste_master = master;
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    user.join();
    expect_output("\r\n");
    for (char expected : {'a', '\n'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, LiveCanonicalQuotingAfterEmptyImageRead)
{
    initial.c_iflag |= ISTRIP;
    initial.c_lflag |= IEXTEN;
    initial.c_cc[VLNEXT] = 22;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x");
        expect_output("?");
        send("ab\026\177c\n");
    });
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '?'), 0u);
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "ab\177c");
    expect_restored();
}

TEST_F(TerminalTest, EditingEchoesTypeaheadOnceWhenMutingTheTerminal)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    send("a");
    expect_output("a");
    paste = "b\n";
    paste_master = master;
    paste_at = PasteAt::mute;
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "ab");
    expect_output("b\r\n?");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadEchoesKeysOnEitherSideOfPrefixSampleOnce)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag &= ~(ICRNL | INLCR | IGNCR);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    for (auto when : {PasteAt::entry, PasteAt::mute}) {
        send("a");
        expect_output("a");
        paste = "b";
        paste_master = master;
        paste_at = when;
        for (char expected : {'a', 'b'}) {
            ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
            EXPECT_EQ(out.b, expected);
        }
        expect_output("b");
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, ReturnDuringDirectReadRestorationCompletesTheLine)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= ICRNL;
    initial.c_iflag &= ~(INLCR | IGNCR);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("x");
    expect_output("x");
    paste = "\r";
    paste_master = master;
    paste_at = PasteAt::final_restore;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    ASSERT_EQ(paste_master, -1);
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, true), 0u);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "");
    expect_output("\r\n");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadEchoesEntirePasteBeforeNewInput)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("ab");
    });
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    user.join();
    expect_output("ab");
    send("c");
    expect_output("c");
    for (char expected : {'b', 'c'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectRestoreIgnoresFreshCarriageReturn)
{
    initial.c_lflag |= ECHO | ECHOCTL;
    initial.c_iflag |= INLCR | IGNCR;
    initial.c_iflag &= ~ICRNL;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("x");
    expect_output("x");
    paste = "\ra\004";
    paste_master = master;
    paste_at = PasteAt::final_restore;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    ASSERT_EQ(paste_master, -1);
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    expect_output("a^D\b\b");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadEchoesTranslatedNewlineWithoutDisplay)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_close(&out, output), 0u);
    output = nullptr;
    ASSERT_EQ(CLU_RT_stream_close(&out, input), 0u);
    input = nullptr;
    slave = open(ptsname(master), O_RDONLY | O_NOCTTY);
    ASSERT_NE(slave, -1);
    input = cluck::new_stream(fdopen(slave, "r"), true, false);
    initial.c_lflag |= ECHONL;
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    paste = "\r";
    paste_master = master;
    paste_at = PasteAt::entry;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, '\n');
    expect_output("\r\n");
    expect_quiet();

    send("x");
    paste = "y\r";
    paste_master = master;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    ASSERT_EQ(paste_master, -1);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    for (char expected : {'y', '\n'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    expect_output("\r\n");
    expect_quiet();

    initial.c_lflag |= ECHO;
    initial.c_iflag &= ~INLCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    send("x");
    expect_output("x");
    paste = "ab\r";
    paste_master = master;
    for (char expected : {'x', 'a', 'b', '\n'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    expect_output("ab\r\n");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, EmptyDirectReadPreservesInputArrivingDuringRestore)
{
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    for (bool echo : {true, false}) {
        if (echo) {
            initial.c_lflag |= ECHO;
        } else {
            initial.c_lflag &= ~ECHO;
            initial.c_iflag |= ICRNL | INLCR;
            initial.c_iflag &= ~IGNCR;
        }
        ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
        paste = echo ? "x" : "\r";
        paste_master = master;
        paste_at = PasteAt::restore;
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 3u);
        ASSERT_EQ(paste_master, -1);
        expect_restored();
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, echo ? 'x' : '\n');
        if (echo) {
            expect_output("x");
        }
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, EmptyDirectReadReturnsKeyCollectedBeforeMute)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    paste = "a";
    paste_master = master;
    paste_at = PasteAt::mute;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    expect_output("a");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 3u);
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadKeepsQuotedReturnAndMapsFollowingInput)
{
    initial.c_lflag |= IEXTEN;
    initial.c_cc[VLNEXT] = 22;
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    for (auto flags : {ICRNL, IGNCR}) {
        initial.c_iflag &= ~(ICRNL | IGNCR);
        initial.c_iflag |= INLCR | flags;
        ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
        ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
        std::jthread user([&] {
            expect_output("!");
            send("\026\r\rx");
        });
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        ASSERT_EQ(out.b, '\r');
        user.join();
        if (flags == ICRNL) {
            ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
            EXPECT_EQ(out.b, '\n');
        }
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, 'x');
        expect_restored();
    }
}

TEST_F(TerminalTest, DirectReadKeepsReturnTypedWhileStopped)
{
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    const pid_t child = fork();
    ASSERT_GE(child, 0);
    if (child == 0) {
        alarm(4);
        if (setpgid(0, 0) != 0) {
            _exit(3);
        }
        signal(SIGTSTP, SIG_DFL);
        _exit(CLU_RT_stream_getc(&out, input) == 0 ? out.b : 1);
    }
    expect_output("!");
    ASSERT_EQ(kill(child, SIGTSTP), 0);
    int status = 0;
    ASSERT_EQ(waitpid(child, &status, WUNTRACED), child);
    ASSERT_TRUE(WIFSTOPPED(status));
    expect_restored();
    send("\r");
    ASSERT_EQ(kill(child, SIGCONT), 0);
    ASSERT_EQ(waitpid(child, &status, 0), child);
    ASSERT_TRUE(WIFEXITED(status));
    EXPECT_EQ(WEXITSTATUS(status), '\n');
    expect_restored();
}

TEST_F(TerminalTest, DirectReadPreservesLiteralNextForTheFollowingKey)
{
    initial.c_lflag |= ECHO | IEXTEN;
    initial.c_cc[VLNEXT] = 22;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("a\026");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    send("\177\n");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 127);
    expect_restored();
}

TEST_F(TerminalTest, DirectReadKeepsStoppedOutputPaused)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= IXON | IXANY;
    initial.c_cc[VSTOP] = 19;
    initial.c_cc[VSTART] = 17;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("a");
    expect_output("a");
    send("\023");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    ASSERT_EQ(write(slave, "Q", 1), 1);
    expect_quiet();
    send("\021");
    expect_output("Q");
    expect_restored();
}

TEST_F(TerminalTest, ResumeDuringDirectHandoffKeepsEchoMuted)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("x");
    expect_output("x");
    const pid_t child = fork();
    ASSERT_GE(child, 0);
    if (child == 0) {
        alarm(4);
        if (setpgid(0, 0) != 0) {
            _exit(3);
        }
        signal(SIGTSTP, SIG_DFL);
        paste_at = PasteAt::stop;
        paste_master = master;
        if (CLU_RT_stream_getc(&out, input) != 0 || out.b != 'x') {
            _exit(1);
        }
        _exit(CLU_RT_stream_getc(&out, input) == 0 && out.b == 'k' ? 0 : 1);
    }
    int status = 0;
    ASSERT_EQ(waitpid(child, &status, WUNTRACED), child);
    ASSERT_TRUE(WIFSTOPPED(status));
    EXPECT_EQ(WSTOPSIG(status), SIGTSTP);
    expect_restored();
    ASSERT_EQ(kill(child, SIGCONT), 0);
    ASSERT_EQ(waitpid(child, &status, 0), child);
    ASSERT_TRUE(WIFEXITED(status));
    EXPECT_EQ(WEXITSTATUS(status), 0);
    expect_output("k");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, GetbufEchoesInputAtNoncanonicalEntry)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    paste = "ab;";
    paste_master = master;
    paste_at = PasteAt::entry;
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), "ab");
    expect_output("ab;");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadPreservesParityMarkedPrefixAcrossHandoff)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= PARMRK;
    initial.c_iflag &= ~(ISTRIP | IGNPAR | IGNBRK);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    send("\377x");
    for (unsigned char expected : std::string_view("\377\377x")) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    expect_restored();
}

TEST_F(TerminalTest, DirectReadDoesNotReapplyInheritedPendingReplay)
{
    initial.c_lflag |= ECHO;
    termios raw = initial;
    raw.c_lflag &= ~(ICANON | ECHO);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &raw), 0);
    send("q");
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'q');
    send("z");
    expect_output("qz");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, DirectReadKeepsEchoAndMappingAcrossHandoff)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    for (auto when : {PasteAt::after_mute, PasteAt::before_mapping}) {
        const bool muted = when == PasteAt::after_mute;
        send("x");
        expect_output("x");
        paste = muted ? "a" : "\r";
        paste_master = master;
        paste_at = when;
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        ASSERT_EQ(out.b, 'x');
        ASSERT_EQ(paste_master, -1);
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, muted ? 'a' : '\n');
        expect_output(muted ? "a" : "\r\n");
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, DirectHandoffPreservesTranslatedReturnAndIgnoresRawReturn)
{
    initial.c_iflag |= INLCR | IGNCR;
    initial.c_iflag &= ~ICRNL;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    for (auto when : {PasteAt::before_mapping, PasteAt::live}) {
        send("x");
        paste_master = master;
        paste_at = when;
        paste = "\r\nz";
        for (char expected : {'x', '\r', 'z'}) {
            ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
            EXPECT_EQ(out.b, expected);
        }
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, TranslateKeysArrivingImmediatelyAfterSwitch)
{
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    paste = "\r";
    paste_master = master;
    paste_at = PasteAt::entry;
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, '\n');
    expect_restored();
}
#endif

TEST_F(TerminalTest, KeysArrivingDuringRestorationFollowPendingKeysAndStillEdit)
{
    initial.c_lflag |= ECHO | ECHOE;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    for (bool erase : {false, true}) {
        std::jthread user([&] {
            expect_output("?");
            send(erase ? "one\nmid\n" : "one\n");
        });
        paste = erase ? "tx\177wo\n" : "two\n";
        paste_master = master;
        ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
        EXPECT_EQ(text_of(out.p), "one");
        user.join();
        expect_restored();
        if (erase) {
            ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
            EXPECT_EQ(text_of(out.p), "mid");
        }
        ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
        EXPECT_EQ(text_of(out.p), "two");
#ifdef __APPLE__
        expect_output(erase ? "one\r\ntx\b \bwo\r\n?mid\r\n?" : "one\r\ntwo\r\n?");
#else
        expect_output(erase ? "one\r\n?mid\r\n?tx\r\n?two\r\n" : "one\r\n?two\r\n");
#endif
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, EditingRestorationTranslatesCarriageReturnsOnce)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send("one\r");
    });
    paste = "two\r";
    paste_master = master;
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "one");
    user.join();
    const int saved = fcntl(slave, F_GETFL);
    ASSERT_NE(saved, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, saved | O_NONBLOCK), 0);
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "two");
#ifdef __APPLE__
    expect_output("one\r\ntwo\r\n?");
#else
    expect_output("one\r\n?two\r\n");
#endif
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, UnbufferedRestorationEchoesAndTranslatesOnce)
{
    initial.c_lflag |= ECHO;
    initial.c_iflag |= ICRNL | INLCR;
    initial.c_iflag &= ~IGNCR;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x");
    });
    paste = "y\r";
    paste_master = master;
    for (char expected : {'x', 'y', '\n'}) {
        ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
        EXPECT_EQ(out.b, expected);
    }
    user.join();
    expect_output("xy\r\n");
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, StripPreservesCanonicalQuotingAndEof)
{
    initial.c_iflag |= ISTRIP;
    initial.c_lflag |= IEXTEN;
    initial.c_cc[VLNEXT] = 22;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x");
    });
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    user.join();
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_NE(flags, -1);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    send("ab\026\177c\nab\004");
    pollfd ready{slave, POLLIN, 0};
    ASSERT_EQ(poll(&ready, 1, 1000), 1);
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "ab\177c");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'b');
    expect_restored();
}

TEST_F(TerminalTest, ImageRestorationStripsBeforeEditingAndNewlineTranslation)
{
    initial.c_iflag |= ICRNL | ISTRIP;
    initial.c_iflag &= ~(IGNCR | INLCR);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    for (auto [tail, expected] : {std::pair{"ab\377\r", "a"}, std::pair{"ab\215", "ab"},
                                  std::pair{"ab\204", "ab"}}) {
        ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
        std::jthread user([&] {
            expect_output("!");
            send("\370");
        });
        paste = tail;
        paste_master = master;
        ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
        EXPECT_EQ(out.b, 0xf8);
        user.join();
        const int saved = fcntl(slave, F_GETFL);
        ASSERT_NE(saved, -1);
        ASSERT_EQ(fcntl(slave, F_SETFL, saved | O_NONBLOCK), 0);
        ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
        EXPECT_EQ(text_of(out.p), expected);
        ASSERT_EQ(fcntl(slave, F_SETFL, saved), 0);
        expect_quiet();
        expect_restored();
    }
}

TEST_F(TerminalTest, ImageRestorationEchoesAndTranslatesTypeaheadOnce)
{
    initial.c_lflag |= ECHO | ECHOCTL;
    clu_slot out{};
#ifdef __APPLE__
    constexpr auto eof_echo = "a^M^D\b\b";
    // XNU echoes the original high byte before libcluck can apply ISTRIP.
    constexpr auto strip_echo = "\341\r\n";
#else
    constexpr auto eof_echo = "a^M";
    constexpr auto strip_echo = "a\r\n";
#endif
    struct Case {
        tcflag_t flags;
        bool line;
    };
    for (auto [flags, line] : {Case{ICRNL, false}, Case{ICRNL, true},
                               Case{ICRNL | INLCR, false}, Case{ICRNL | INLCR, true},
                               Case{ICRNL | ISTRIP, true}, Case{INLCR | IGNCR, false}}) {
        SCOPED_TRACE(testing::Message() << "flags=" << flags << " line=" << line);
        const bool eof = flags & IGNCR;
        const bool strip = flags & ISTRIP;
        initial.c_iflag &= ~(ICRNL | INLCR | IGNCR | ISTRIP);
        initial.c_iflag |= flags;
        ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
        ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, line), 0u);
        ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
        std::jthread user([&] {
            expect_output("!");
            send(strip ? "\370" : "x");
        });
        paste = eof ? "a\n\004" : strip ? "\341\r" : "a\r";
        paste_master = master;
        ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
        EXPECT_EQ(out.b, strip ? 0xf8 : 'x');
        user.join();
        expect_restored();
        const int saved = fcntl(slave, F_GETFL);
        ASSERT_NE(saved, -1);
        ASSERT_EQ(fcntl(slave, F_SETFL, saved | O_NONBLOCK), 0);
        if (line) {
            ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
            EXPECT_EQ(text_of(out.p), "a");
        } else {
            ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
            EXPECT_EQ(out.b, 'a');
            ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
            EXPECT_EQ(out.b, eof ? '\r' : '\n');
        }
        ASSERT_EQ(fcntl(slave, F_SETFL, saved), 0);
        expect_output(eof ? eof_echo : strip ? strip_echo : "a\r\n");
        expect_quiet();
        expect_restored();
    }
}
#endif

TEST_F(TerminalTest, QueuedCanonicalEofSurvivesTheSwitchToGetbuf)
{
    send(std::string("a\0b\n", 4) + static_cast<char>(initial.c_cc[VEOF]));
    pollfd ready{slave, POLLIN, 0};
    ASSERT_EQ(poll(&ready, 1, 1000), 1);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), std::string("a\0b\n", 4));
    EXPECT_EQ(CLU_RT_stream_getc(&out, input), 2u);
    expect_restored();
}

TEST_F(TerminalTest, FailedDirectReadRestoresTheModeAndDoesNotLatchEof)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 3u);
    EXPECT_FALSE(text_of(out.p).empty());
    expect_restored();
    ASSERT_EQ(fcntl(slave, F_SETFL, flags), 0);
    send("again\n");
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "again");
}

TEST_F(TerminalTest, NonblockingRetriesWaitForTheRestOfTheLine)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    send("ab");
    expect_output("ab");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 3u);
    expect_restored();
    expect_output("?");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 3u);
    expect_quiet();
    ASSERT_EQ(fcntl(slave, F_SETFL, flags), 0);
    send("c\n");
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "abc");
    expect_output("c\r\n");
    expect_restored();
}

TEST_F(TerminalTest, AnUnfinishedGetbufCanBeReadInPartsAndReset)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    const int flags = fcntl(slave, F_GETFL);
    ASSERT_EQ(fcntl(slave, F_SETFL, flags | O_NONBLOCK), 0);
    send("ab\ncd");
    expect_output("ab\r\ncd");
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make(";")), 3u);
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "b");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 3u);
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'c');
    ASSERT_EQ(CLU_RT_stream_reset(&out, input), 0u);
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 3u);
    expect_restored();
}

TEST_F(TerminalTest, UnbufferedWritesAreVisibleImmediately)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_get_output_buffered(&out, output), 0u);
    EXPECT_TRUE(out.b);
    ASSERT_EQ(CLU_RT_stream_puts(&out, output, make("before")), 0u);
    ASSERT_EQ(CLU_RT_stream_set_output_buffered(&out, output, false), 0u);
    expect_output("before");
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    expect_output("!");
    ASSERT_EQ(CLU_RT_stream_get_output_buffered(&out, output), 0u);
    EXPECT_FALSE(out.b);
    ASSERT_EQ(CLU_RT_stream_set_output_buffered(&out, output, true), 0u);
    ASSERT_EQ(CLU_RT_stream_puts(&out, output, make("after")), 0u);
    expect_quiet();
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '\n'), 0u);
    expect_output("after\r\n");
}

TEST_F(TerminalTest, GetbufAllowsErasingAcrossANewlineAndLeavesTheDelimiter)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send("a\nb\177\177c\nd;");
    });
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), "ac\nd");
    expect_restored();
    ASSERT_EQ(CLU_RT_stream_get_lineno(&out, input), 0u);
    EXPECT_EQ(out.i, 2);
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, ';');
}

TEST_F(TerminalTest, RedisplayUsesTheUnfinishedLineAndImageConsumesTheBufferedNewline)
{
    initial.c_lflag |= ECHO;
#ifdef IUTF8
    initial.c_iflag |= IUTF8;
#endif
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("unused")), 0u);
    ASSERT_EQ(CLU_RT_stream_putleft(&out, output, make("name"), 5), 0u);
    std::jthread user([&] {
        expect_output("name ");
#ifdef IUTF8
        send("a\303\251\177\n");
#else
        send("ax\177\n");
#endif
    });
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make("\n")), 0u);
    EXPECT_EQ(text_of(out.p), "a");
#ifdef IUTF8
    expect_output("a\303\251\r\nname a\r\n");
#else
    expect_output("ax\r\nname a\r\n");
#endif
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, '\n');
    ASSERT_EQ(CLU_RT_stream_get_lineno(&out, input), 0u);
    EXPECT_EQ(out.i, 2);
    expect_restored();
}

TEST_F(TerminalTest, GetbufEditsOnlyNewInputAndReturnsPartialTextBeforeEof)
{
    clu_slot out{};
    send("prefix\n");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'p');
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send(std::string(1, initial.c_cc[VERASE]) + "last" + static_cast<char>(initial.c_cc[VEOF]));
    });
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make("")), 0u);
    EXPECT_EQ(text_of(out.p), "refix\nlast");
    EXPECT_EQ(CLU_RT_stream_getc(&out, input), 2u);
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, ImageTypeaheadStaysRawUntilANormalRead)
{
    initial.c_iflag |= ICRNL;
    initial.c_iflag &= ~(IGNCR | INLCR);
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x\ra\rb\r\n");
    });
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, '\r');
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    ASSERT_EQ(text_of(out.p), "a");
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'b');
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, '\n');
    expect_restored();
}

TEST_F(TerminalTest, NormalUnbufferedReadsEchoImageTypeaheadOnce)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("xa");
    });
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    user.join();
    expect_quiet();
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'a');
    expect_output("a");
    send("b");
    expect_output("b");
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'b');
    expect_quiet();
    expect_restored();
}

TEST_F(TerminalTest, GetbufEchoesOnlyKeysTypedAfterTheCanonicalPrefix)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    send("abc");
    expect_output("abc");
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send("d;");
    });
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, input, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), "abcd");
    user.join();
    expect_output("d;");
    expect_restored();
}

TEST_F(TerminalTest, DirectReadsDoNotWaitForNewlineAndRestoreTheTerminal)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    ASSERT_EQ(CLU_RT_stream_get_input_buffered(&out, input), 0u);
    EXPECT_TRUE(out.b);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    {
        std::jthread user([&] {
            expect_output("!");
            send("\r");
        });
        ASSERT_EQ(CLU_RT_stream_getc_image(&out, input), 0u);
        EXPECT_EQ(out.b, '\r');
    }
    expect_restored();
    expect_quiet();
    ASSERT_EQ(CLU_RT_stream_set_input_buffered(&out, input, false), 0u);
    ASSERT_EQ(CLU_RT_stream_get_input_buffered(&out, input), 0u);
    EXPECT_FALSE(out.b);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '!'), 0u);
    std::jthread user([&] {
        expect_output("!");
        send("x");
    });
    ASSERT_EQ(CLU_RT_stream_getc(&out, input), 0u);
    EXPECT_EQ(out.b, 'x');
    expect_restored();
}

TEST(TerminalOperations, PipeHasNoPromptOrBufferingAndGetbufBehavesLikeGets)
{
    int ends[2];
    ASSERT_EQ(pipe(ends), 0);
    ASSERT_EQ(write(ends[1], "ab;c", 4), 4);
    close(ends[1]);
    void *s = cluck::new_stream(fdopen(ends[0], "r"), true, false);
    clu_slot out{};
    EXPECT_EQ(CLU_RT_stream_set_prompt(&out, s, make("?")), 0u);
    ASSERT_EQ(CLU_RT_stream_get_prompt(&out, s), 0u);
    EXPECT_EQ(text_of(out.p), "");
    for (auto query : {CLU_RT_stream_get_input_buffered, CLU_RT_stream_get_output_buffered}) {
        ASSERT_EQ(query(&out, s), 0u);
        EXPECT_FALSE(out.b);
    }
    for (auto set : {CLU_RT_stream_set_input_buffered, CLU_RT_stream_set_output_buffered}) {
        ASSERT_EQ(set(&out, s, true), 2u);
        EXPECT_FALSE(text_of(out.p).empty());
    }
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, s, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), "ab");
    ASSERT_EQ(CLU_RT_stream_getc_image(&out, s), 0u);
    EXPECT_EQ(out.b, ';');
    ASSERT_EQ(CLU_RT_stream_getbuf(&out, s, make(";")), 0u);
    EXPECT_EQ(text_of(out.p), "c");
    EXPECT_EQ(CLU_RT_stream_getbuf(&out, s, make(";")), 2u);
    EXPECT_EQ(CLU_RT_stream_close(&out, s), 0u);
    EXPECT_EQ(CLU_RT_stream_getbuf(&out, s, make(";")), 3u);
}
} // namespace
