#include "stream.h"
#include "stream_internal.h"
#include "test_gc.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstdio>
#include <string>

using cluck::test::make;

namespace
{
// A stream to a temporary file, so a test can read back what was written.
class TempStream
{
  public:
    TempStream() : file_(std::tmpfile()), stream_(cluck::new_stream(file_))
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
    CLU_RT_stream_puts(out.stream(), make(std::string("a\0b", 3)));
    CLU_RT_stream_puts(out.stream(), make(""));
    CLU_RT_stream_puts(out.stream(), make("c"));
    EXPECT_EQ(out.contents(), std::string("a\0bc", 4));
}

TEST(StreamRuntimeTest, PutlEndsTheLine)
{
    TempStream out;
    CLU_RT_stream_putl(out.stream(), make("first"));
    CLU_RT_stream_putl(out.stream(), make(""));
    CLU_RT_stream_puts(out.stream(), make("par"));
    CLU_RT_stream_putl(out.stream(), make("tial"));
    EXPECT_EQ(out.contents(), "first\n\npartial\n");
}

TEST(StreamRuntimeTest, PrimaryOutputIsOneStreamToStandardOutput)
{
    void *primary = CLU_RT_stream_primary_output();
    EXPECT_EQ(CLU_RT_stream_primary_output(), primary);
    EXPECT_EQ(static_cast<cluck::RuntimeStream *>(primary)->file, stdout);
}

TEST(StreamRuntimeTest, PrimaryOutputWritesToStandardOutput)
{
    testing::internal::CaptureStdout();
    CLU_RT_stream_puts(CLU_RT_stream_primary_output(), make("hello, "));
    CLU_RT_stream_putl(CLU_RT_stream_primary_output(), make("world"));
    std::fflush(stdout);
    EXPECT_EQ(testing::internal::GetCapturedStdout(), "hello, world\n");
}

TEST(StreamRuntimeTest, StreamsComeFromTheCollector)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    EXPECT_EQ(gc_kind(CLU_RT_stream_primary_output()), GcKind::PointerFree);
    TempStream out;
    EXPECT_EQ(gc_kind(out.stream()), GcKind::PointerFree);
}

#if GTEST_HAS_DEATH_TEST
TEST(StreamRuntimeDeathTest, WritingToAStreamThatCannotBeWrittenAborts)
{
    std::FILE *input = std::fopen("/dev/null", "r");
    ASSERT_NE(input, nullptr);
    void *stream = cluck::new_stream(input);
    EXPECT_DEATH(CLU_RT_stream_puts(stream, make("x")), "puts: not_possible");
    EXPECT_DEATH(CLU_RT_stream_putl(stream, make("")), "putl: not_possible");
    std::fclose(input);
}
#endif
