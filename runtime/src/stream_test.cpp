#include "runtime.h"
#include "stream.h"
#include "stream_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <fcntl.h>
#include <sys/resource.h>
#include <unistd.h>

#include <cstdio>
#include <cstdlib>
#include <string>

using cluck::test::make;
using cluck::test::normal;
using cluck::test::normal_bool;
using cluck::test::text_of;

namespace
{
using Query = uint32_t (*)(clu_slot *, const void *);
using Command = uint32_t (*)(clu_slot *, void *);

bool ask(Query query, const void *stream)
{
    return normal_bool([&](clu_slot *out) { return query(out, stream); });
}

void run(Command command, void *stream)
{
    normal([&](clu_slot *out) { return command(out, stream); });
}

void putc(void *stream, char c)
{
    normal([&](clu_slot *out) {
        return CLU_RT_stream_putc(out, stream, static_cast<uint8_t>(c));
    });
}

char getc(void *stream)
{
    return static_cast<char>(
        normal([&](clu_slot *out) { return CLU_RT_stream_getc(out, stream); }).b);
}

char peekc(void *stream)
{
    return static_cast<char>(
        normal([&](clu_slot *out) { return CLU_RT_stream_peekc(out, stream); }).b);
}

bool empty(void *stream)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_stream_empty(out, stream); });
}

std::string getl(void *stream)
{
    return text_of(normal([&](clu_slot *out) { return CLU_RT_stream_getl(out, stream); }).p);
}

std::string gets(void *stream, const std::string &terminators)
{
    return text_of(normal([&](clu_slot *out) {
                       return CLU_RT_stream_gets(out, stream, make(terminators));
                   }).p);
}

// Call `check` with each operation that signals end_of_file.
template <typename Check> void each_input_operation(void *stream, Check check)
{
    check([=](clu_slot *out) { return CLU_RT_stream_getc(out, stream); });
    check([=](clu_slot *out) { return CLU_RT_stream_peekc(out, stream); });
    check([=](clu_slot *out) { return CLU_RT_stream_getl(out, stream); });
    check([=](clu_slot *out) { return CLU_RT_stream_gets(out, stream, make("x")); });
}

void expect_end_of_file(void *stream)
{
    EXPECT_TRUE(empty(stream));
    each_input_operation(stream, [](auto call) {
        clu_slot out[1] = {};
        EXPECT_EQ(call(out), 2u);
    });
}

// A stream that reads `text`.
void *input_of(const std::string &text)
{
    std::FILE *file = std::tmpfile();
    std::fwrite(text.data(), 1, text.size(), file);
    std::rewind(file);
    return cluck::new_stream(file, true, false);
}

// The message of the signal that `call` must raise with `status`.
template <typename Call> std::string signalled(uint32_t status, Call call)
{
    clu_slot out[1] = {};
    EXPECT_EQ(call(out), status);
    return out[0].p == nullptr ? "" : text_of(out[0].p);
}

// A stream to a temporary file, so a test can read back what was written.
class TempStream
{
  public:
    TempStream() : file_(std::tmpfile()), stream_(cluck::new_stream(file_, false, true))
    {
    }
    ~TempStream()
    {
        std::fclose(file_);
    }
    TempStream(const TempStream &) = delete;
    TempStream &operator=(const TempStream &) = delete;

    void *stream() const
    {
        return stream_;
    }

    std::string contents() const
    {
        std::fflush(file_);
        std::rewind(file_);
        std::string text;
        for (int c = std::fgetc(file_); c != EOF; c = std::fgetc(file_)) {
            text.push_back(static_cast<char>(c));
        }
        return text;
    }

  private:
    std::FILE *file_;
    cluck::RuntimeStream *stream_;
};
} // namespace

TEST(StreamRuntimeTest, PutsWritesEveryByteWithNoNewline)
{
    TempStream out;
    cluck::test::stream_puts(out.stream(), make(std::string("a\0b", 3)));
    cluck::test::stream_puts(out.stream(), make(""));
    cluck::test::stream_puts(out.stream(), make("c"));
    EXPECT_EQ(out.contents(), std::string("a\0bc", 4));
}

TEST(StreamRuntimeTest, PutlEndsTheLine)
{
    TempStream out;
    cluck::test::stream_putl(out.stream(), make("first"));
    cluck::test::stream_putl(out.stream(), make(""));
    cluck::test::stream_puts(out.stream(), make("par"));
    cluck::test::stream_putl(out.stream(), make("tial"));
    EXPECT_EQ(out.contents(), "first\n\npartial\n");
}

TEST(StreamRuntimeTest, PrimaryOutputIsOneStreamToStandardOutput)
{
    void *primary = cluck::test::stream_primary_output();
    EXPECT_EQ(cluck::test::stream_primary_output(), primary);
    EXPECT_EQ(static_cast<cluck::RuntimeStream *>(primary)->file, stdout);
}

TEST(StreamRuntimeTest, PrimaryOutputWritesToStandardOutput)
{
    testing::internal::CaptureStdout();
    cluck::test::stream_puts(cluck::test::stream_primary_output(), make("hello, "));
    cluck::test::stream_putl(cluck::test::stream_primary_output(), make("world"));
    std::fflush(stdout);
    EXPECT_EQ(testing::internal::GetCapturedStdout(), "hello, world\n");
}

TEST(StreamRuntimeTest, StreamsComeFromTheCollector)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    EXPECT_EQ(gc_kind(cluck::test::stream_primary_output()), GcKind::PointerFree);
    TempStream out;
    EXPECT_EQ(gc_kind(out.stream()), GcKind::PointerFree);
}

TEST(StreamRuntimeTest, WritingToAStreamThatCannotBeWrittenSignalsNotPossible)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    // The stream claims to be writable, so the write itself fails.
    std::FILE *input = std::fopen("/dev/null", "r");
    ASSERT_NE(input, nullptr);
    void *stream = cluck::new_stream(input, false, true);

    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_stream_puts(out, stream, make("x")), 2u);
    ASSERT_NE(out[0].p, nullptr);
    EXPECT_FALSE(text_of(out[0].p).empty());
    EXPECT_EQ(gc_kind(out[0].p), GcKind::PointerFree);
    EXPECT_FALSE(std::ferror(input));

    out[0].p = nullptr;
    EXPECT_EQ(CLU_RT_stream_putl(out, stream, make("")), 2u);
    ASSERT_NE(out[0].p, nullptr);
    EXPECT_FALSE(text_of(out[0].p).empty());
    EXPECT_EQ(gc_kind(out[0].p), GcKind::PointerFree);
    EXPECT_FALSE(std::ferror(input));

    out[0].p = nullptr;
    EXPECT_EQ(CLU_RT_stream_putl(out, stream, make("x")), 2u);
    ASSERT_NE(out[0].p, nullptr);
    EXPECT_FALSE(text_of(out[0].p).empty());
    EXPECT_EQ(gc_kind(out[0].p), GcKind::PointerFree);
    EXPECT_FALSE(std::ferror(input));

    std::fclose(input);
}

TEST(StreamRuntimeTest, StandardStreamsHaveTheirOwnDirections)
{
    void *input = normal([](clu_slot *out) { return CLU_RT_stream_primary_input(out); }).p;
    void *error = normal([](clu_slot *out) { return CLU_RT_stream_error_output(out); }).p;
    EXPECT_EQ(static_cast<cluck::RuntimeStream *>(input)->file, stdin);
    EXPECT_EQ(static_cast<cluck::RuntimeStream *>(error)->file, stderr);
    EXPECT_TRUE(ask(CLU_RT_stream_can_read, input));
    EXPECT_FALSE(ask(CLU_RT_stream_can_write, input));
    EXPECT_FALSE(ask(CLU_RT_stream_can_read, error));
    EXPECT_TRUE(ask(CLU_RT_stream_can_write, error));
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_putc(out, input, 'x'); }),
              "stream is not open for writing");
}

TEST(StreamRuntimeTest, PeekcAndEmptyLeaveTheCharacterForGetc)
{
    void *in = input_of("a\xff");
    EXPECT_FALSE(empty(in));
    EXPECT_EQ(peekc(in), 'a');
    EXPECT_EQ(peekc(in), 'a');
    EXPECT_EQ(getc(in), 'a');
    // As a signed char, 0xff is EOF.
    EXPECT_FALSE(empty(in));
    EXPECT_EQ(peekc(in), '\xff');
    EXPECT_EQ(getc(in), '\xff');
    expect_end_of_file(in);
    run(CLU_RT_stream_reset, in);
    EXPECT_EQ(getc(in), 'a');
    run(CLU_RT_stream_close, in);
}

TEST(StreamRuntimeTest, GetlReadsEachLineWithOrWithoutAFinalNewline)
{
    const std::string line(200, 'q');
    for (const char *end : {"", "\n"}) {
        SCOPED_TRACE(end);
        void *in = input_of(std::string("a\0b\n\n", 5) + line + "\nlast" + end);
        EXPECT_EQ(getl(in), std::string("a\0b", 3));
        EXPECT_EQ(getl(in), "");
        EXPECT_EQ(getl(in), line);
        EXPECT_EQ(getc(in), 'l');
        EXPECT_EQ(getl(in), "ast");
        expect_end_of_file(in);
        run(CLU_RT_stream_close, in);
    }
}

TEST(StreamRuntimeTest, GetsLeavesTheTerminatorInTheStream)
{
    void *in = input_of("one,two\nthree;rest");
    EXPECT_EQ(gets(in, ";,"), "one");
    EXPECT_EQ(gets(in, ";,"), "");
    EXPECT_EQ(getc(in), ',');
    EXPECT_EQ(gets(in, ";,"), "two\nthree");
    EXPECT_EQ(gets(in, ""), ";rest");
    expect_end_of_file(in);
    run(CLU_RT_stream_close, in);
}

TEST(StreamRuntimeTest, InputErrorsAreNotTheEndOfTheFile)
{
    // Reading a directory fails.
    void *directory = cluck::new_stream(std::fopen("/", "r"), true, false);
    each_input_operation(directory, [](auto call) {
        EXPECT_EQ(signalled(3, call), "Is a directory");
    });
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_empty(out, directory); }),
              "Is a directory");
    run(CLU_RT_stream_close, directory);

    TempStream output;
    each_input_operation(output.stream(), [](auto call) {
        EXPECT_EQ(signalled(3, call), "stream is not open for reading");
    });
}

TEST(StreamRuntimeTest, PutcWritesAnyByte)
{
    TempStream out;
    putc(out.stream(), '\0');
    putc(out.stream(), '\xff');
    putc(out.stream(), '\n');
    EXPECT_EQ(out.contents(), std::string("\0\xff\n", 3));
}

TEST(StreamRuntimeTest, FlushMakesOutputVisible)
{
    int ends[2];
    ASSERT_EQ(pipe(ends), 0);
    void *stream = cluck::new_stream(fdopen(ends[1], "w"), false, true);
    cluck::test::stream_puts(stream, make("quack"));
    run(CLU_RT_stream_flush, stream);
    char bytes[8];
    EXPECT_EQ(read(ends[0], bytes, sizeof(bytes)), 5);
    // A pipe has no first character to go back to.
    EXPECT_NE(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_reset(out, stream); }), "");
    run(CLU_RT_stream_close, stream);
    EXPECT_EQ(read(ends[0], bytes, sizeof(bytes)), 0);
    close(ends[0]);
}

TEST(StreamRuntimeTest, ResetWritesFromTheFirstCharacterUnlessTheFileOnlyAppends)
{
    TempStream out;
    cluck::test::stream_puts(out.stream(), make("duck"));
    run(CLU_RT_stream_reset, out.stream());
    cluck::test::stream_puts(out.stream(), make("l"));
    EXPECT_EQ(out.contents(), "luck");

    void *append = cluck::new_stream(std::fopen("/dev/null", "a"), false, true);
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_reset(out, append); }),
              "stream only writes at the end");
    run(CLU_RT_stream_close, append);
}

TEST(StreamRuntimeTest, ClosedStreamsRefuseEverythingThatCanSignal)
{
    void *stream = cluck::new_stream(std::tmpfile(), true, true);
    EXPECT_FALSE(ask(CLU_RT_stream_is_closed, stream));
    run(CLU_RT_stream_close, stream);
    EXPECT_TRUE(ask(CLU_RT_stream_is_closed, stream));
    EXPECT_FALSE(ask(CLU_RT_stream_can_read, stream));
    EXPECT_FALSE(ask(CLU_RT_stream_can_write, stream));
    EXPECT_FALSE(ask(CLU_RT_stream_is_terminal, stream));
    run(CLU_RT_stream_flush, stream);
    run(CLU_RT_stream_close, stream);
    const auto refused = [&](auto call) { EXPECT_EQ(signalled(2, call), "stream is closed"); };
    refused([&](clu_slot *out) { return CLU_RT_stream_putc(out, stream, 'x'); });
    refused([&](clu_slot *out) { return CLU_RT_stream_puts(out, stream, make("")); });
    refused([&](clu_slot *out) { return CLU_RT_stream_putl(out, stream, make("")); });
    refused([&](clu_slot *out) { return CLU_RT_stream_reset(out, stream); });
    refused([&](clu_slot *out) { return CLU_RT_stream_empty(out, stream); });
    each_input_operation(
        stream, [](auto call) { EXPECT_EQ(signalled(3, call), "stream is closed"); });
}

TEST(StreamRuntimeTest, OnlyATerminalIsATerminal)
{
    const int master = posix_openpt(O_RDWR | O_NOCTTY);
    ASSERT_NE(master, -1);
    ASSERT_EQ(grantpt(master), 0);
    ASSERT_EQ(unlockpt(master), 0);
    void *terminal = cluck::new_stream(std::fopen(ptsname(master), "r"), true, false);
    EXPECT_TRUE(ask(CLU_RT_stream_is_terminal, terminal));
    run(CLU_RT_stream_close, terminal);
    close(master);
    TempStream file;
    EXPECT_FALSE(ask(CLU_RT_stream_is_terminal, file.stream()));
}

TEST(StreamRuntimeTest, CloseReportsAnErrorTheProgramWasNotToldAbout)
{
    std::FILE *file = std::fopen("/dev/null", "r");
    // This sets the error flag, as a failed automatic flush does.
    std::fputc('x', file);
    void *stream = cluck::new_stream(file, false, true);
    EXPECT_EQ(signalled(1, [&](clu_slot *out) { return CLU_RT_stream_close(out, stream); }),
              "output lost closing a stream: Input/output error");
}

TEST(StreamRuntimeTest, WritingToAPipeNobodyReadsSignalsNotPossible)
{
    int ends[2];
    ASSERT_EQ(pipe(ends), 0);
    close(ends[0]);
    std::FILE *file = fdopen(ends[1], "w");
    std::setvbuf(file, nullptr, _IONBF, 0);
    void *stream = cluck::new_stream(file, false, true);
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_putc(out, stream, 'x'); }),
              "Broken pipe");
    run(CLU_RT_stream_close, stream);
}

#if GTEST_HAS_DEATH_TEST
// Runs in a child process, because it closes standard output.
TEST(StreamRuntimeDeathTest, ClosingStandardOutputEndsItForAReader)
{
    EXPECT_EXIT(
        {
            int ends[2];
            char bytes[8];
            if (pipe(ends) != 0 || dup2(ends[1], STDOUT_FILENO) == -1) {
                std::exit(99);
            }
            close(ends[1]);
            void *primary = cluck::test::stream_primary_output();
            cluck::test::stream_puts(primary, make("bye"));
            // No descriptor is free, so close can only reuse its own.
            rlimit none;
            none.rlim_cur = none.rlim_max = 3;
            setrlimit(RLIMIT_NOFILE, &none);
            run(CLU_RT_stream_close, primary);
            const bool ended = read(ends[0], bytes, sizeof(bytes)) == 3 &&
                               read(ends[0], bytes, sizeof(bytes)) == 0;
            const bool closed = cluck::test::stream_primary_output() == primary &&
                                ask(CLU_RT_stream_is_closed, primary);
            const bool reserved = fcntl(STDOUT_FILENO, F_GETFD) != -1;
            std::exit(ended && closed && reserved ? CLU_RT_finish(0) : 98);
        },
        testing::ExitedWithCode(0), "");
}
#endif

#if defined(__linux__)
TEST(StreamRuntimeTest, CloseFailsWhenBufferedOutputIsLost)
{
    for (bool flush : {false, true}) {
        SCOPED_TRACE(flush);
        void *stream = cluck::new_stream(std::fopen("/dev/full", "w"), false, true);
        cluck::test::stream_puts(stream, make("lost"));
        if (flush) {
            run(CLU_RT_stream_flush, stream);
        }
        EXPECT_EQ(signalled(1, [&](clu_slot *out) { return CLU_RT_stream_close(out, stream); }),
                  "output lost closing a stream: No space left on device");
        EXPECT_EQ(cluck::unreported_flush_errors, 0);
        EXPECT_TRUE(ask(CLU_RT_stream_is_closed, stream));
    }
}
#endif
