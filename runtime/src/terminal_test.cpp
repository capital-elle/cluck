#include "file_name.h"
#include "stream_internal.h"
#include "stream.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <fcntl.h>
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

#include <csignal>
#include <cstdlib>
#include <string>
#include <thread>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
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

    // Primary streams are cached for the lifetime of the process.
    void with_primaries(int in, int out, auto check, auto interact)
    {
        const pid_t child = fork();
        ASSERT_GE(child, 0);
        if (child == 0) {
            alarm(4);
            if (dup2(in, STDIN_FILENO) < 0 || dup2(out, STDOUT_FILENO) < 0) {
                _exit(1);
            }
            check();
            _exit(HasFailure() ? 1 : 0);
        }
        interact();
        int status = 0;
        ASSERT_EQ(waitpid(child, &status, 0), child);
        ASSERT_TRUE(WIFEXITED(status));
        EXPECT_EQ(WEXITSTATUS(status), 0);
    }
};

TEST_F(TerminalTest, PrimaryTerminalFlushesThePromptBeforeReadingOnTheSameStream)
{
    const auto converse = [&](bool output_first) {
        clu_slot in{}, out{}, result{};
        if (output_first) {
            ASSERT_EQ(CLU_RT_stream_primary_output(&out), 0u);
        }
        ASSERT_EQ(CLU_RT_stream_primary_input(&in), 0u);
        ASSERT_EQ(CLU_RT_stream_primary_output(&out), 0u);
        ASSERT_EQ(in.p, out.p);
        for (auto query : {CLU_RT_stream_can_read, CLU_RT_stream_can_write,
                           CLU_RT_stream_get_input_buffered, CLU_RT_stream_get_output_buffered}) {
            ASSERT_EQ(query(&result, in.p), 0u);
            EXPECT_TRUE(result.b);
        }
        ASSERT_EQ(CLU_RT_stream_puts(&result, in.p, make("reply? ")), 0u);
        expect_quiet();
        std::jthread user([&] {
            expect_output("reply? ");
            send("y");
        });
        ASSERT_EQ(CLU_RT_stream_getc_image(&result, in.p), 0u);
        EXPECT_EQ(result.b, 'y');
        ASSERT_EQ(CLU_RT_stream_close(&result, out.p), 0u);
        EXPECT_FALSE(isatty(STDIN_FILENO));
        EXPECT_FALSE(isatty(STDOUT_FILENO));
        ASSERT_EQ(CLU_RT_stream_is_closed(&result, in.p), 0u);
        EXPECT_TRUE(result.b);
    };
    with_primaries(slave, slave, [&] { converse(false); }, [] {});
    expect_restored();

    const int reader = open(ptsname(master), O_RDONLY | O_NOCTTY);
    const int writer = open(ptsname(master), O_WRONLY | O_NOCTTY);
    ASSERT_NE(reader, -1);
    ASSERT_NE(writer, -1);
    with_primaries(reader, writer, [&] { converse(true); }, [] {});
    expect_restored();
    close(reader);
    close(writer);
}

TEST_F(TerminalTest, ControllingTerminalAndItsSlaveShareThePrimaryStream)
{
    const auto check = [&] {
        ASSERT_NE(setsid(), -1);
        ASSERT_EQ(ioctl(slave, TIOCSCTTY, 0), 0);
        const int tty = open("/dev/tty", O_WRONLY);
        ASSERT_NE(tty, -1);
        ASSERT_EQ(dup2(tty, STDOUT_FILENO), STDOUT_FILENO);
        close(tty);
        clu_slot in{}, out{}, result{};
        ASSERT_EQ(CLU_RT_stream_primary_input(&in), 0u);
        ASSERT_EQ(CLU_RT_stream_primary_output(&out), 0u);
        ASSERT_EQ(in.p, out.p);
        // The fixture opened output before this child acquired its controlling terminal.
        ASSERT_EQ(CLU_RT_stream_puts(&result, output, make("reply? ")), 0u);
        ASSERT_EQ(CLU_RT_stream_getc_image(&result, in.p), 0u);
        EXPECT_EQ(result.b, 'y');
        ASSERT_EQ(CLU_RT_stream_putl(&result, in.p, make("ready")), 0u);
    };
    with_primaries(slave, slave, check, [&] {
        expect_output("reply? ");
        send("y");
        expect_output("ready\r\n");
    });
}

#ifdef __linux__
TEST_F(TerminalTest, DetachedReaderFlushesInheritedTerminalOutput)
{
    const auto launch = [&] {
        ASSERT_NE(setsid(), -1);
        ASSERT_EQ(ioctl(slave, TIOCSCTTY, 0), 0);
        const int tty = open("/dev/tty", O_WRONLY);
        ASSERT_NE(tty, -1);
        const auto converse = [] {
            ASSERT_NE(setsid(), -1);
            clu_slot in{}, out{}, result{};
            ASSERT_EQ(CLU_RT_stream_primary_input(&in), 0u);
            ASSERT_EQ(CLU_RT_stream_primary_output(&out), 0u);
            ASSERT_EQ(CLU_RT_stream_puts(&result, out.p, make("reply? ")), 0u);
            ASSERT_EQ(CLU_RT_stream_getc_image(&result, in.p), 0u);
            EXPECT_EQ(result.b, 'y');
        };
        with_primaries(slave, tty, converse, [] {});
        close(tty);
    };
    with_primaries(slave, slave, launch, [&] {
        expect_output("reply? ");
        send("y");
    });
}
#endif

TEST_F(TerminalTest, RedirectedOrRestrictedPrimariesStaySeparate)
{
    const auto separate = [](bool readable, bool writable) {
        clu_slot in{}, out{}, result{};
        ASSERT_EQ(CLU_RT_stream_primary_output(&out), 0u);
        ASSERT_EQ(CLU_RT_stream_primary_input(&in), 0u);
        ASSERT_NE(in.p, out.p);
        EXPECT_EQ(static_cast<cluck::RuntimeStream *>(in.p)->file, stdin);
        EXPECT_EQ(static_cast<cluck::RuntimeStream *>(out.p)->file, stdout);
        ASSERT_EQ(CLU_RT_stream_putc(&result, in.p, 'x'), 2u);
        EXPECT_EQ(text_of(result.p), "stream is not open for writing");
        ASSERT_EQ(CLU_RT_stream_getc(&result, out.p), 3u);
        EXPECT_EQ(text_of(result.p), "stream is not open for reading");
        ASSERT_EQ(CLU_RT_stream_can_write(&result, in.p), 0u);
        EXPECT_FALSE(result.b);
        ASSERT_EQ(CLU_RT_stream_can_read(&result, out.p), 0u);
        EXPECT_FALSE(result.b);
        ASSERT_EQ(CLU_RT_stream_can_read(&result, in.p), 0u);
        EXPECT_EQ(result.b, readable);
        ASSERT_EQ(CLU_RT_stream_can_write(&result, out.p), 0u);
        EXPECT_EQ(result.b, writable);
    };
    with_primaries(slave, master, [&] { separate(true, true); }, [] {});

    const int peer = posix_openpt(O_RDWR | O_NOCTTY);
    ASSERT_NE(peer, -1);
    ASSERT_EQ(grantpt(peer), 0);
    ASSERT_EQ(unlockpt(peer), 0);
    const int other = open(ptsname(peer), O_RDWR | O_NOCTTY);
    ASSERT_NE(other, -1);
    with_primaries(slave, other, [&] { separate(true, true); }, [] {});
    close(other);
    close(peer);

    const int redirected = open("/dev/null", O_RDWR);
    ASSERT_NE(redirected, -1);
    with_primaries(slave, redirected, [&] { separate(true, true); }, [] {});
    with_primaries(redirected, slave, [&] { separate(true, true); }, [] {});
    close(redirected);

    const int reader = open(ptsname(master), O_RDONLY | O_NOCTTY);
    const int writer = open(ptsname(master), O_WRONLY | O_NOCTTY);
    ASSERT_NE(reader, -1);
    ASSERT_NE(writer, -1);
    with_primaries(reader, reader, [&] { separate(true, false); }, [] {});
    with_primaries(writer, writer, [&] { separate(false, true); }, [] {});
    close(reader);
    close(writer);
}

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
// Deliver a second batch after the last read, immediately before restoring canonical mode.
int paste_master = -1;
extern "C" int __real_tcsetattr(int, int, const termios *);
extern "C" int __wrap_tcsetattr(int fd, int action, const termios *mode)
{
    if (paste_master != -1 && (mode->c_lflag & ICANON)) {
        EXPECT_EQ(write(paste_master, "tx\177wo\n", 6), 6);
        paste_master = -1;
        pollfd ready{fd, POLLIN, 0};
        EXPECT_EQ(poll(&ready, 1, 1000), 1);
    }
    return __real_tcsetattr(fd, action, mode);
}

TEST_F(TerminalTest, KeysArrivingDuringRestorationFollowPendingKeysAndStillEdit)
{
    initial.c_lflag |= ECHO;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    std::jthread user([&] {
        expect_output("?");
        send("one\nmid\n");
    });
    paste_master = master;
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "one");
    expect_restored();
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "mid");
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "two");
    expect_restored();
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
    ASSERT_EQ(CLU_RT_stream_putc_image(&out, output, '\a'), 0u);
    expect_output("\a");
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
    EXPECT_EQ(out.i, 1);
    expect_restored();
}

TEST_F(TerminalTest, RedisplayLeavesOutImageBytes)
{
    initial.c_lflag |= ECHO;
    initial.c_cc[VREPRINT] = 18;
    ASSERT_EQ(tcsetattr(slave, TCSANOW, &initial), 0);
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_puts(&out, output, make("ready")), 0u);
    ASSERT_EQ(CLU_RT_stream_putc_image(&out, output, '\a'), 0u);
    ASSERT_EQ(CLU_RT_stream_putc_image(&out, output, 'X'), 0u);
    expect_quiet();
    ASSERT_EQ(CLU_RT_stream_putc_image(&out, output, '\n'), 0u);
    ASSERT_EQ(CLU_RT_stream_putc(&out, output, '>'), 0u);
    std::jthread user([&] {
        expect_output("ready\aX\r\n>");
        send("a\022b\n");
    });
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "ab");
    user.join();
    expect_output("a\r\nready>ab\r\n");
}

TEST_F(TerminalTest, ImageBytesAloneDoNotReplaceThePrompt)
{
    clu_slot out{};
    ASSERT_EQ(CLU_RT_stream_set_prompt(&out, input, make("?")), 0u);
    ASSERT_EQ(CLU_RT_stream_puts(&out, output, make("done\n")), 0u);
    ASSERT_EQ(CLU_RT_stream_putc_image(&out, output, '\a'), 0u);
    std::jthread user([&] {
        expect_output("done\r\n\a?");
        send("x\n");
    });
    ASSERT_EQ(CLU_RT_stream_getl(&out, input), 0u);
    EXPECT_EQ(text_of(out.p), "x");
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
