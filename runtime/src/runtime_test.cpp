#include "outcome.h"
#include "runtime.h"
#include "test_gc.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstdio>
#include <cstdlib>
#include <string>

using cluck::test::make;
using cluck::test::text_of;

TEST(RuntimeTest, OutOfMemoryIsAFailureWithOnePrebuiltMessage)
{
    clu_slot first[1] = {};
    clu_slot second[1] = {};
    EXPECT_EQ(cluck::fail_out_of_memory(first), CLU_RT_FAILURE);
    EXPECT_EQ(cluck::fail_out_of_memory(second), CLU_RT_FAILURE);
    EXPECT_EQ(text_of(first[0].p), "out of memory");
    EXPECT_EQ(first[0].p, second[0].p);
    EXPECT_EQ(cluck::test::gc_kind(first[0].p), cluck::test::GcKind::PointerFree);
}

TEST(RuntimeTest, FinishReturnsTheProgramsStatusWhenOutputIsWritten)
{
    for (int32_t status : {0, 1, 42, -1}) {
        EXPECT_EQ(CLU_RT_finish(status), status);
    }
}

TEST(RuntimeTest, UncaughtFailureWritesTheWholeMessageAndReturnsOne)
{
    const std::string message("a\0b", 3);
    testing::internal::CaptureStderr();
    const int32_t status = CLU_RT_uncaught_failure(make(message));
    EXPECT_EQ(testing::internal::GetCapturedStderr(), "failure: " + message + "\n");
    EXPECT_EQ(status, 1);
}

#if GTEST_HAS_DEATH_TEST
#if defined(__linux__)
// Writes to /dev/full always fail with ENOSPC, so the program's buffered
// output is lost when it is flushed.
TEST(RuntimeDeathTest, FinishReportsOutputLostOnAFailedFlush)
{
    EXPECT_EXIT(
        {
            if (std::freopen("/dev/full", "w", stdout) == nullptr) {
                std::exit(99);
            }
            std::fputs("lost", stdout);
            std::exit(CLU_RT_finish(0));
        },
        testing::ExitedWithCode(1), "cluck: error writing to standard output");
}
#endif

TEST(RuntimeDeathTest, BadStatusAborts)
{
    EXPECT_DEATH(CLU_RT_bad_status(7), "cluck: internal error: invalid status 7");
}
#endif
