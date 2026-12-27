#include "date.h"
#include "file_name.h"
#include "runtime.h"
#include "stream.h"
#include "stream_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <fcntl.h>
#include <sys/ioctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iterator>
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

char getc_image(void *stream)
{
    return static_cast<char>(
        normal([&](clu_slot *out) { return CLU_RT_stream_getc_image(out, stream); }).b);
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

int64_t line_number(void *stream)
{
    return normal([&](clu_slot *out) { return CLU_RT_stream_get_lineno(out, stream); }).i;
}

using PutField = uint32_t (*)(clu_slot *, void *, const void *, int64_t);

// Call `check` with each field operation, on an empty string.
template <typename Check> void each_field_operation(void *stream, int64_t width, Check check)
{
    for (PutField put :
         {CLU_RT_stream_putzero, CLU_RT_stream_putleft, CLU_RT_stream_putright}) {
        check([=](clu_slot *out) { return put(out, stream, make(""), width); });
    }
    check([=](clu_slot *out) { return CLU_RT_stream_putspace(out, stream, width); });
}

// Call `check` with each operation that signals end_of_file.
template <typename Check> void each_input_operation(void *stream, Check check)
{
    check([=](clu_slot *out) { return CLU_RT_stream_getc(out, stream); });
    check([=](clu_slot *out) { return CLU_RT_stream_getc_image(out, stream); });
    check([=](clu_slot *out) { return CLU_RT_stream_getbuf(out, stream, make("x")); });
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

void *string_input(const std::string &text)
{
    return normal([&](clu_slot *out) { return CLU_RT_stream_create_input(out, make(text)); }).p;
}

void *contents(void *stream)
{
    return normal([&](clu_slot *out) { return CLU_RT_stream_get_contents(out, stream); }).p;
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

// What `put` writes for `text` in a field of `width`.
std::string field(PutField put, const std::string &text, int64_t width)
{
    TempStream file;
    normal([&](clu_slot *out) { return put(out, file.stream(), make(text), width); });
    return file.contents();
}
} // namespace

TEST(StreamRuntimeTest, StringInputSuppliesOnlyAMissingFinalNewline)
{
    expect_end_of_file(string_input(""));
    void *in = string_input("duck\n");
    EXPECT_EQ(getl(in), "duck");
    expect_end_of_file(in);

    in = string_input("duck");
    EXPECT_EQ(getc(in), 'd');
    run(CLU_RT_stream_reset, in);
    EXPECT_EQ(getl(in), "duck");
    EXPECT_EQ(line_number(in), 2);
    expect_end_of_file(in);

    in = string_input(std::string("a\0\xff", 3));
    EXPECT_TRUE(ask(CLU_RT_stream_can_read, in));
    EXPECT_FALSE(ask(CLU_RT_stream_can_write, in));
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_putc(out, in, 'x'); }),
              "stream is not open for writing");
    EXPECT_EQ(gets(in, std::string(1, '\0')), "a");
    EXPECT_EQ(getc(in), '\0');
    EXPECT_EQ(getc(in), '\xff');
    EXPECT_EQ(gets(in, "\n"), "");
    EXPECT_FALSE(empty(in));
    EXPECT_EQ(peekc(in), '\n');
    normal([&](clu_slot *out) { return CLU_RT_stream_set_lineno(out, in, 99); });
    EXPECT_EQ(line_number(in), 1);
    EXPECT_EQ(getc(in), '\n');
    EXPECT_EQ(line_number(in), 2);
    expect_end_of_file(in);
    run(CLU_RT_stream_reset, in);
    EXPECT_EQ(line_number(in), 1);
    EXPECT_EQ(gets(in, ""), std::string("a\0\xff\n", 4));
    expect_end_of_file(in);
}

TEST(StreamRuntimeTest, StringOutputKeepsEarlierResultsIntactAcrossGrowthAndReset)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    auto *s = static_cast<cluck::RuntimeStream *>(normal(CLU_RT_stream_create_output).p);
    EXPECT_EQ(gc_kind(s), GcKind::Scanned);
    EXPECT_EQ(gc_kind(s->output), GcKind::PointerFree);
    EXPECT_TRUE(ask(CLU_RT_stream_can_write, s));
    EXPECT_FALSE(ask(CLU_RT_stream_can_read, s));
    EXPECT_EQ(signalled(3, [&](clu_slot *out) { return CLU_RT_stream_getc(out, s); }),
              "stream is not open for reading");
    EXPECT_EQ(text_of(contents(s)), "");
    cluck::test::stream_puts(s, make(std::string("a\0b", 3)));
    void *first = contents(s);
    EXPECT_EQ(gc_kind(first), GcKind::PointerFree);
    putc(s, '!');
    normal([&](clu_slot *out) { return CLU_RT_stream_putzero(out, s, make("-5"), 4); });
    normal([&](clu_slot *out) { return CLU_RT_stream_putspace(out, s, 200); });
    cluck::test::stream_putl(s, make("end"));
    run(CLU_RT_stream_flush, s);
    EXPECT_EQ(gc_kind(s->output), GcKind::PointerFree);
    EXPECT_EQ(text_of(contents(s)), std::string("a\0b!-005", 8) + std::string(200, ' ') + "end\n");
    run(CLU_RT_stream_reset, s);
    EXPECT_EQ(text_of(contents(s)), "");
    putc(s, 'x');
    EXPECT_EQ(signalled(1, [&](clu_slot *out) {
                  return CLU_RT_stream_putspace(out, s, INT64_MAX);
              }),
              "out of memory");
    EXPECT_EQ(text_of(contents(s)), "x");
    EXPECT_EQ(text_of(first), std::string("a\0b", 3));
}

TEST(StreamRuntimeTest, OnlyOpenStringOutputHasContents)
{
    TempStream file;
    void *input = string_input("duck");
    void *output = normal(CLU_RT_stream_create_output).p;
    for (void *s : {file.stream(), input}) {
        EXPECT_NE(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_get_contents(out, s); }),
                  "");
    }
    for (void *s : {input, output}) {
        EXPECT_FALSE(ask(CLU_RT_stream_is_closed, s));
        EXPECT_FALSE(ask(CLU_RT_stream_is_terminal, s));
        EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_get_name(out, s); }),
                  "stream has no file name");
        for (Query limit : {CLU_RT_stream_get_line_length, CLU_RT_stream_get_page_length}) {
            clu_slot out[1] = {};
            EXPECT_EQ(limit(out, s), 2u);
        }
        run(CLU_RT_stream_close, s);
        EXPECT_TRUE(ask(CLU_RT_stream_is_closed, s));
        EXPECT_FALSE(ask(CLU_RT_stream_can_read, s));
        EXPECT_FALSE(ask(CLU_RT_stream_can_write, s));
        EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_get_contents(out, s); }),
                  "stream is closed");
    }
}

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
    // A stream holds its path.
    using cluck::test::GcKind;
    EXPECT_EQ(gc_kind(cluck::test::stream_primary_output()), GcKind::Scanned);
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

TEST(StreamRuntimeTest, ErrorOutputIsWriteOnly)
{
    void *error = normal([](clu_slot *out) { return CLU_RT_stream_error_output(out); }).p;
    EXPECT_EQ(static_cast<cluck::RuntimeStream *>(error)->file, stderr);
    EXPECT_FALSE(ask(CLU_RT_stream_can_read, error));
    EXPECT_TRUE(ask(CLU_RT_stream_can_write, error));
}

TEST(StreamRuntimeTest, ImageWritesKeepEveryByteInOrder)
{
    const std::string bytes("a\n\0\r\xff", 5);
    TempStream file;
    void *string = normal(CLU_RT_stream_create_output).p;
    for (void *out : {file.stream(), string}) {
        for (char c : bytes) {
            normal([&](clu_slot *slot) { return CLU_RT_stream_putc_image(slot, out, c); });
        }
        normal([&](clu_slot *slot) { return CLU_RT_stream_puts(slot, out, make("b")); });
    }
    EXPECT_EQ(file.contents(), bytes + "b");
    EXPECT_EQ(text_of(contents(string)), bytes + "b");
    run(CLU_RT_stream_close, string);
    EXPECT_EQ(
        signalled(2, [&](clu_slot *out) { return CLU_RT_stream_putc_image(out, string, 'x'); }),
        "stream is closed");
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
    EXPECT_EQ(signalled(3,
                        [&](clu_slot *out) {
                            return CLU_RT_stream_get_lineno(out, output.stream());
                        }),
              "stream is not open for reading");
}

TEST(StreamRuntimeTest, PutcWritesAnyByte)
{
    TempStream out;
    putc(out.stream(), '\0');
    putc(out.stream(), '\xff');
    putc(out.stream(), '\n');
    EXPECT_EQ(out.contents(), std::string("\0\xff\n", 3));
}

TEST(StreamRuntimeTest, FieldsArePaddedToTheirWidth)
{
    EXPECT_EQ(field(CLU_RT_stream_putleft, "duck", 6), "duck  ");
    EXPECT_EQ(field(CLU_RT_stream_putright, "duck", 6), "  duck");
    // Zeros go before the first digit or '.', or at the end if there is neither.
    EXPECT_EQ(field(CLU_RT_stream_putzero, "-5", 4), "-005");
    EXPECT_EQ(field(CLU_RT_stream_putzero, "$.59", 6), "$00.59");
    EXPECT_EQ(field(CLU_RT_stream_putzero, "duck", 6), "duck00");
    for (PutField put :
         {CLU_RT_stream_putzero, CLU_RT_stream_putleft, CLU_RT_stream_putright}) {
        EXPECT_EQ(field(put, "-55", 2), "-55");
    }
    TempStream file;
    normal([&](clu_slot *out) { return CLU_RT_stream_putspace(out, file.stream(), 3); });
    EXPECT_EQ(file.contents(), "   ");
}

TEST(StreamRuntimeTest, FieldOperationsSignalInNameOrder)
{
    TempStream file;
    each_field_operation(file.stream(), -1, [](auto call) {
        clu_slot out[1] = {};
        EXPECT_EQ(call(out), 2u);
    });
    EXPECT_EQ(file.contents(), "");

    // The stream claims to be writable, so writing the padding fails.
    void *broken = cluck::new_stream(std::fopen("/dev/null", "r"), false, true);
    each_field_operation(broken, 1,
                         [](auto call) { EXPECT_NE(signalled(3, call), ""); });
    run(CLU_RT_stream_close, broken);
}

TEST(StreamRuntimeTest, LineNumbersCountTheNewlinesRead)
{
    void *in = input_of("one\n\nthree\nfour\nfive");
    EXPECT_EQ(line_number(in), 1);
    EXPECT_EQ(gets(in, "\n"), "one");
    EXPECT_EQ(peekc(in), '\n');
    EXPECT_FALSE(empty(in));
    EXPECT_EQ(line_number(in), 1);
    EXPECT_EQ(getc(in), '\n');
    EXPECT_EQ(line_number(in), 2);
    EXPECT_EQ(getl(in), "");
    EXPECT_EQ(line_number(in), 3);
    EXPECT_EQ(gets(in, "v"), "three\nfour\nfi");
    EXPECT_EQ(line_number(in), 5);
    normal([&](clu_slot *out) { return CLU_RT_stream_set_lineno(out, in, 40); });
    // No newline ends the last line, so there is no line after it.
    EXPECT_EQ(getl(in), "ve");
    EXPECT_EQ(line_number(in), 5);
    run(CLU_RT_stream_reset, in);
    EXPECT_EQ(line_number(in), 1);
    run(CLU_RT_stream_close, in);
}

TEST(StreamRuntimeTest, ImageReadsDoNotCountNewlines)
{
    // The string stream supplies the final newline.
    for (void *in : {input_of("a\nb\nc\n"), string_input("a\nb\nc")}) {
        EXPECT_EQ(getc_image(in), 'a');
        EXPECT_EQ(peekc(in), '\n');
        EXPECT_EQ(getc_image(in), '\n');
        EXPECT_EQ(line_number(in), 1);
        EXPECT_EQ(getl(in), "b");
        EXPECT_EQ(line_number(in), 2);
        EXPECT_EQ(getc_image(in), 'c');
        EXPECT_EQ(getc_image(in), '\n');
        EXPECT_EQ(line_number(in), 2);
        expect_end_of_file(in);
        run(CLU_RT_stream_reset, in);
        EXPECT_EQ(line_number(in), 1);
        EXPECT_EQ(getc(in), 'a');
        EXPECT_EQ(getc(in), '\n');
        EXPECT_EQ(line_number(in), 2);
        run(CLU_RT_stream_close, in);
    }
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
    refused([&](clu_slot *out) { return CLU_RT_stream_get_name(out, stream); });
    refused([&](clu_slot *out) { return CLU_RT_stream_empty(out, stream); });
    refused([&](clu_slot *out) { return CLU_RT_stream_set_lineno(out, stream, 1); });
    const auto refused_third = [](auto call) {
        EXPECT_EQ(signalled(3, call), "stream is closed");
    };
    each_input_operation(stream, refused_third);
    each_field_operation(stream, 0, refused_third);
    // The width is checked before the stream.
    each_field_operation(stream, -1, [](auto call) {
        clu_slot out[1] = {};
        EXPECT_EQ(call(out), 2u);
    });
    refused_third([&](clu_slot *out) { return CLU_RT_stream_get_lineno(out, stream); });
}

TEST(StreamRuntimeTest, OnlyATerminalIsATerminalAndHasLimits)
{
    const int master = posix_openpt(O_RDWR | O_NOCTTY);
    ASSERT_NE(master, -1);
    ASSERT_EQ(grantpt(master), 0);
    ASSERT_EQ(unlockpt(master), 0);
    void *terminal = cluck::new_stream(std::fopen(ptsname(master), "r"), true, false);
    EXPECT_TRUE(ask(CLU_RT_stream_is_terminal, terminal));
    const auto expect_no_limits = [](void *stream) {
        for (Query limit : {CLU_RT_stream_get_line_length, CLU_RT_stream_get_page_length}) {
            clu_slot out[1] = {};
            EXPECT_EQ(limit(out, stream), 2u);
        }
    };
    winsize size{};
    ASSERT_EQ(ioctl(master, TIOCSWINSZ, &size), 0);
    expect_no_limits(terminal);
    size.ws_row = 24;
    size.ws_col = 80;
    ASSERT_EQ(ioctl(master, TIOCSWINSZ, &size), 0);
    const auto limit_of = [&](Query limit) {
        return normal([&](clu_slot *out) { return limit(out, terminal); }).i;
    };
    EXPECT_EQ(limit_of(CLU_RT_stream_get_line_length), 80);
    EXPECT_EQ(limit_of(CLU_RT_stream_get_page_length), 24);
    run(CLU_RT_stream_close, terminal);
    expect_no_limits(terminal);
    close(master);
    TempStream file;
    EXPECT_FALSE(ask(CLU_RT_stream_is_terminal, file.stream()));
    expect_no_limits(file.stream());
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

namespace
{
namespace fs = std::filesystem;

void *parse(const std::string &path)
{
    return normal([&](clu_slot *out) { return CLU_RT_file_name_parse(out, make(path)); }).p;
}

uint32_t open_stream(clu_slot *out, const std::string &path, const char *mode)
{
    return CLU_RT_stream_open(out, parse(path), make(mode));
}

void *opened(const std::string &path, const char *mode)
{
    return normal([&](clu_slot *out) { return open_stream(out, path, mode); }).p;
}

std::string refused_open(const std::string &path, const char *mode)
{
    return signalled(2, [&](clu_slot *out) { return open_stream(out, path, mode); });
}

std::string name_of(void *stream)
{
    void *name = normal([&](clu_slot *out) { return CLU_RT_stream_get_name(out, stream); }).p;
    return text_of(
        normal([&](clu_slot *out) { return CLU_RT_file_name_unparse(out, name); }).p);
}

// Each test gets an empty directory.
class StreamFileTest : public testing::Test
{
  protected:
    StreamFileTest()
    {
        std::string path = fs::canonical(fs::temp_directory_path()) / "cluck_stream-XXXXXX";
        directory_ = mkdtemp(path.data());
    }
    ~StreamFileTest() override
    {
        fs::remove_all(directory_);
    }

    std::string at(const std::string &name) const
    {
        return directory_ / name;
    }

    void write(const std::string &name, const std::string &text) const
    {
        std::ofstream(at(name)) << text;
    }

    std::string contents(const std::string &path) const
    {
        std::ifstream file(path);
        return {std::istreambuf_iterator<char>(file), {}};
    }

    fs::path directory_;
};
} // namespace

TEST_F(StreamFileTest, SettingTheDateFlushesOutputAndPreservesAccessTime)
{
    auto *s = opened(at("stamp"), "write");
    auto *stamp = normal([](auto *out) {
                      return CLU_RT_date_create_with_tz(out, 1, 1, 1970, 1, 0, 0, make("+01:00"));
                  }).p;
    putc(s, 'x');
    const timespec times[2] = {{123456789, 0}, {0, UTIME_OMIT}};
    ASSERT_EQ(utimensat(AT_FDCWD, at("stamp").c_str(), times, 0), 0);
    struct stat before, after;
    ASSERT_EQ(stat(at("stamp").c_str(), &before), 0);
    normal([&](auto *out) { return CLU_RT_stream_set_date(out, s, stamp); });
    run(CLU_RT_stream_close, s);
    ASSERT_EQ(stat(at("stamp").c_str(), &after), 0);
    EXPECT_EQ(after.st_atime, before.st_atime);
    EXPECT_EQ(after.st_mtime, 0);
    auto *input = opened(at("stamp"), "read");
    auto *read = normal([&](auto *out) { return CLU_RT_stream_get_date(out, input); }).p;
    EXPECT_TRUE(normal_bool([&](auto *out) { return CLU_RT_date_same_instant(out, stamp, read); }));
    run(CLU_RT_stream_close, input);
    auto *append = opened(at("stamp"), "append");
    ASSERT_EQ(stat(at("stamp").c_str(), &after), 0);
    EXPECT_GT(after.st_mtime, 0);
    run(CLU_RT_stream_close, append);
}

TEST_F(StreamFileTest, AnOutOfRangeDateCannotSilentlyChangeTheTimestamp)
{
    auto *s = opened(at("stamp"), "write");
    struct stat before, after;
    ASSERT_EQ(stat(at("stamp").c_str(), &before), 0);
    for (int64_t year : {1000000000000LL, 3000LL}) {
        auto *stamp = normal([&](auto *out) {
                          return CLU_RT_date_create_with_tz(out, 1, 1, year, 0, 0, 0, make("UTC"));
                      }).p;
        clu_slot out[1]{};
        auto status = CLU_RT_stream_set_date(out, s, stamp);
        ASSERT_EQ(stat(at("stamp").c_str(), &after), 0);
        if (status == CLU_RT_NORMAL) {
            EXPECT_EQ(year, 3000);
            EXPECT_EQ(after.st_mtime, 32503680000LL);
        } else {
            EXPECT_EQ(status, CLU_RT_FIRST_SIGNAL);
            EXPECT_EQ(after.st_mtime, before.st_mtime);
        }
    }
    run(CLU_RT_stream_close, s);
}

TEST(StreamTest, OnlyOpenStorageFilesHaveDates)
{
    void *closed = cluck::new_stream(std::tmpfile(), true, false);
    run(CLU_RT_stream_close, closed);
    void *device = cluck::new_stream(std::fopen("/dev/null", "r"), true, false);
    auto *now = normal(CLU_RT_now).p;
    for (void *s : {closed, device, string_input("")}) {
        EXPECT_FALSE(
            signalled(2, [&](auto *out) { return CLU_RT_stream_get_date(out, s); }).empty());
        EXPECT_FALSE(
            signalled(2, [&](auto *out) { return CLU_RT_stream_set_date(out, s, now); }).empty());
    }
    run(CLU_RT_stream_close, device);
}

TEST_F(StreamFileTest, EachModeOpensTheFileItsOwnWay)
{
    for (const char *mode : {"write", "append"}) {
        SCOPED_TRACE(mode);
        // The first pass creates the file.
        void *out = opened(at(mode), mode);
        EXPECT_FALSE(ask(CLU_RT_stream_can_read, out));
        EXPECT_TRUE(ask(CLU_RT_stream_can_write, out));
        cluck::test::stream_putl(out, make("a long first line"));
        run(CLU_RT_stream_close, out);
        out = opened(at(mode), mode);
        cluck::test::stream_puts(out, make("second"));
        run(CLU_RT_stream_close, out);
    }
    EXPECT_EQ(contents(at("write")), "second");
    EXPECT_EQ(contents(at("append")), "a long first line\nsecond");

    void *in = opened(at("append"), "read");
    EXPECT_TRUE(ask(CLU_RT_stream_can_read, in));
    EXPECT_FALSE(ask(CLU_RT_stream_can_write, in));
    EXPECT_EQ(getl(in), "a long first line");
    EXPECT_EQ(getl(in), "second");
    expect_end_of_file(in);
    run(CLU_RT_stream_close, in);
}

TEST_F(StreamFileTest, WriteStreamMakesCompleteLinesVisibleBeforeClose)
{
    const auto path = at("log");
    void *out = opened(path, "write");
    cluck::test::stream_putl(out, make("hello"));
    EXPECT_EQ(contents(path), "hello\n");
    cluck::test::stream_puts(out, make("second\npartial"));
    EXPECT_EQ(contents(path), "hello\nsecond\n");
    run(CLU_RT_stream_close, out);
    EXPECT_EQ(contents(path), "hello\nsecond\npartial");
}

TEST_F(StreamFileTest, AppendStreamsShareAFileWithoutSplittingLines)
{
    const auto path = at("log");
    void *first = opened(path, "append");
    void *second = opened(path, "append");
    cluck::test::stream_puts(first, make("one "));
    cluck::test::stream_putl(second, make("two"));
    cluck::test::stream_putl(first, make("line"));
    EXPECT_EQ(contents(path), "two\none line\n");
    run(CLU_RT_stream_close, first);
    run(CLU_RT_stream_close, second);
}

TEST_F(StreamFileTest, OpenSaysWhyItIsNotPossible)
{
    for (const char *mode : {"", "Read", "r", "writes"}) {
        EXPECT_EQ(refused_open(at("new"), mode), "bad access mode");
    }
    EXPECT_FALSE(fs::exists(at("new")));
    EXPECT_EQ(refused_open(at("new"), "read"), "No such file or directory");
    for (const char *mode : {"read", "write", "append"}) {
        EXPECT_EQ(refused_open(directory_, mode), "wrong file type");
    }
}

TEST_F(StreamFileTest, NamedFilesKeepTheirNameAndAnonymousFilesHaveNone)
{
    write("file", "x");
    void *in = opened(at("file"), "read");
    EXPECT_EQ(name_of(in), at("file"));
    run(CLU_RT_stream_close, in);
    TempStream file;
    EXPECT_EQ(signalled(2, [&](clu_slot *out) { return CLU_RT_stream_get_name(out, file.stream()); }),
              "stream has no file name");
}

TEST_F(StreamFileTest, WriteModeOpensDeviceAndFifo)
{
    void *null_stream = opened("/dev/null", "write");
    cluck::test::stream_puts(null_stream, make("discarded"));
    run(CLU_RT_stream_close, null_stream);

    const std::string fifo_path = at("fifo");
    ASSERT_EQ(mkfifo(fifo_path.c_str(), 0600), 0);
    const int reader = open(fifo_path.c_str(), O_RDONLY | O_NONBLOCK);
    ASSERT_NE(reader, -1);
    void *fifo_stream = opened(fifo_path, "write");
    cluck::test::stream_puts(fifo_stream, make("quack"));
    run(CLU_RT_stream_close, fifo_stream);
    char bytes[8];
    EXPECT_EQ(read(reader, bytes, sizeof(bytes)), 5);
    EXPECT_EQ(std::string(bytes, 5), "quack");
    EXPECT_EQ(read(reader, bytes, sizeof(bytes)), 0);
    close(reader);
}

#if GTEST_HAS_DEATH_TEST && defined(__linux__)
using StreamFileDeathTest = StreamFileTest;

TEST_F(StreamFileDeathTest, FailedFdopenLeavesTheFileUnchanged)
{
    write("file", "keep me");
    const std::string path = at("file");
    EXPECT_EXIT(
        {
            void *name = parse(path);
            void *mode = make("write");
            // Keep the collector's free lists stocked for the stream and path so only fdopen's
            // malloc fails under the address-space limit.
            GC_FREE(cluck::new_stream(nullptr, false, true));
            GC_FREE(make(path + " "));

            // Touch stack pages now so stack growth does not fault after lowering RLIMIT_AS.
            volatile char stack_pad[32768];
            stack_pad[0] = 0;
            stack_pad[sizeof(stack_pad) - 1] = 0;
            (void)stack_pad;

            rlimit saved{};
            if (getrlimit(RLIMIT_AS, &saved) != 0) {
                std::exit(99);
            }
            rlimit limited = saved;
            limited.rlim_cur = 1;
            if (setrlimit(RLIMIT_AS, &limited) != 0) {
                std::exit(98);
            }

            void *volatile sink = nullptr;
            for (size_t size = size_t{1} << 20; size > 0; size /= 2) {
                while (void *block = std::malloc(size)) {
                    sink = block;
                }
            }
            for (size_t size = 4096; size > 0; size -= 8) {
                while (void *block = std::malloc(size)) {
                    sink = block;
                }
            }
            (void)sink;

            clu_slot out[1] = {};
            const uint32_t status = CLU_RT_stream_open(out, name, mode);
            setrlimit(RLIMIT_AS, &saved);
            const bool failed = status == CLU_RT_FAILURE && text_of(out[0].p) == "out of memory";
            std::exit(failed ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
    EXPECT_EQ(contents(path), "keep me");
}
#endif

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

TEST_F(StreamFileTest, TextOutputReportsAFailedWriteAtTheNewline)
{
    for (const char *mode : {"write", "append"}) {
        SCOPED_TRACE(mode);
        void *stream = opened("/dev/full", mode);
        void *line = make("lost");
        EXPECT_EQ(signalled(2, [&](auto *out) { return CLU_RT_stream_putl(out, stream, line); }),
                  "No space left on device");
        run(CLU_RT_stream_close, stream);
    }
}
#endif
