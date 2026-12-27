#include "array_internal.h"
#include "file_name.h"
#include "outcome.h"
#include "runtime.h"
#include "stream_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <fcntl.h>
#include <gtest/gtest.h>
#include <unistd.h>

#include <cstdio>
#include <cstdlib>
#include <limits>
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
// A file opened by the program must not become its standard output.
TEST(RuntimeDeathTest, AMissingStandardOutputStaysUnusable)
{
    EXPECT_EXIT(
        {
            close(STDOUT_FILENO);
            CLU_RT_init_v1();
            if (open("/dev/null", O_WRONLY) <= STDERR_FILENO) {
                std::exit(99);
            }
            std::fputs("lost", stdout);
            std::exit(CLU_RT_finish(0));
        },
        testing::ExitedWithCode(1), "cluck: error writing to standard output");
}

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

TEST(RuntimeDeathTest, FinishReportsOutputLostInAStreamLeftOpen)
{
    for (bool flush : {false, true}) {
        SCOPED_TRACE(flush);
        EXPECT_EXIT(
            {
                auto *stream = cluck::new_stream(std::fopen("/dev/full", "w"), false, true);
                cluck::test::stream_puts(stream, make("lost"));
                clu_slot out{};
                if (flush) {
                    CLU_RT_stream_flush(&out, stream);
                }
                std::exit(CLU_RT_finish(0));
            },
            testing::ExitedWithCode(1), "cluck: error writing to a stream");
    }
}
#endif

TEST(RuntimeDeathTest, BadStatusAborts)
{
    EXPECT_DEATH(CLU_RT_bad_status(7), "cluck: internal error: invalid status 7");
}
#endif

#if GTEST_HAS_DEATH_TEST
namespace
{
// Run `call` with the heap used up, in a child process, and check that it
// signals failure("out of memory").
template <typename Call> void expect_out_of_memory(Call call)
{
    EXPECT_EXIT(
        {
            cluck::test::exhaust_heap();
            clu_slot out[1] = {};
            const bool failed =
                call(out) == CLU_RT_FAILURE && text_of(out[0].p) == "out of memory";
            std::exit(failed ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}
} // namespace

TEST(OutOfMemoryDeathTest, EveryAllocatingOperationSignalsFailure)
{
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_array_create(out, 1, 8); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_array_new(out, 8); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_array_predict(out, 1, 4, 8); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_array_fill(out, 1, 4, 0, 8); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_int_unparse(out, 42); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_real_unparse(out, 1.5); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_e_form(out, 1.5, 1, 1); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_f_form(out, 1.5, 1, 1); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_g_form(out, 1.5, 1, 1); });
    const void *literal = make("2.5");
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_real_parse(out, literal); });
    const void *text = make("abc");
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_file_name_parse(out, text); });
    expect_out_of_memory([=](clu_slot *out) {
        return CLU_RT_file_name_create(out, text, text, text, text);
    });
    const auto file = cluck::test::normal([=](clu_slot *out) {
        return CLU_RT_file_name_parse(out, text);
    });
    expect_out_of_memory([=](clu_slot *out) {
        return CLU_RT_file_name_make_output(out, file.p, text);
    });
    const auto with_dir = cluck::test::normal([=](clu_slot *out) {
        return CLU_RT_file_name_parse(out, make("dir/abc"));
    });
    expect_out_of_memory([=](clu_slot *out) {
        return CLU_RT_file_name_make_output(out, with_dir.p, text);
    });
    expect_out_of_memory([=](clu_slot *out) {
        return CLU_RT_file_name_make_temp(out, text, text, text);
    });
    const auto *read = make("read");
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_open(out, file.p, read); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_string_c2s(out, 'a'); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_concat(out, text, text); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_append(out, text, 'd'); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_rest(out, text, 2); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_substr(out, text, 1, 2); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_s2ac(out, text); });
    void *chars = cluck::test::string_s2ac(text);
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_ac2s(out, chars); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_s2sc(out, text); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_string_sc2s(out, chars); });
    expect_out_of_memory([](clu_slot *out) { return CLU_RT_stream_primary_output(out); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_create_input(out, text); });
    expect_out_of_memory(CLU_RT_stream_create_output);
    void *output = cluck::test::normal(CLU_RT_stream_create_output).p;
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_get_contents(out, output); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_putspace(out, output, 8192); });
    auto *stream = cluck::new_stream(stdin, true, false);
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_putc(out, stream, 'x'); });
    expect_out_of_memory([=](clu_slot *out) { return CLU_RT_stream_getl(out, stream); });
    const auto *native = reinterpret_cast<const clu_string *>(text);
    expect_out_of_memory([=](clu_slot *out) {
        const char *cstr = nullptr;
        return clu_string_cstr(out, native, &cstr);
    });
}

namespace
{
void ignore_payload(void *)
{
}

const clu_foreign_type finalized_type = {"finalized", ignore_payload};
} // namespace

TEST(OutOfMemoryDeathTest, ForeignObjectWhoseFinalizerCantBeRegisteredIsNull)
{
    // Freeing one block of the foreign object's size, after the heap is used up, leaves room for
    // the object but not for the collector's record of its finalizer.
    EXPECT_EXIT(
        {
            void *payload = clu_alloc(16);
            void *spare = GC_MALLOC(2 * sizeof(void *));
            cluck::test::exhaust_heap();
            GC_FREE(spare);
            std::exit(clu_foreign_new(&finalized_type, payload) == nullptr ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}

TEST(OutOfMemoryDeathTest, FillSignalsFailureWhenItsElementsDontFit)
{
    // A capped heap still has room for the header, so only the storage fails.
    EXPECT_EXIT(
        {
            GC_disable();
            GC_set_max_heap_size(GC_get_heap_size());
            clu_slot out[1] = {};
            const bool failed = CLU_RT_array_fill(out, 1, int64_t{1} << 24, 0, 8) ==
                                    CLU_RT_FAILURE &&
                                text_of(out[0].p) == "out of memory";
            std::exit(failed ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}

TEST(OutOfMemoryTest, FillThatNoAddressSpaceCanHoldSignalsFailure)
{
    clu_slot out[1] = {};
    const auto size = static_cast<int64_t>(std::numeric_limits<size_t>::max() / 8 + 1);
    EXPECT_EQ(CLU_RT_array_fill(out, 1, size, 0, 8), CLU_RT_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "out of memory");
}

TEST(OutOfMemoryDeathTest, AFailedAppendLeavesTheArrayUnchanged)
{
    // The first append allocates the element storage. The 65th doubles 512 bytes of storage to
    // 1024, which no collector block for the old storage can hold, so it must allocate.
    for (uint64_t elements : {0, 64}) {
        for (auto *append : {CLU_RT_array_constructor_addh, CLU_RT_array_addl}) {
            auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_create(1, 8));
            for (uint64_t i = 0; i < elements; ++i) {
                cluck::test::array_addh(array, i);
            }
            const auto before = *array;
            expect_out_of_memory([=](clu_slot *out) {
                const uint32_t status = append(out, array, 99);
                const bool unchanged = array->low == before.low && array->size == before.size &&
                                       array->capacity == before.capacity &&
                                       array->elements == before.elements;
                return unchanged ? status : CLU_RT_NORMAL;
            });
        }
    }
}
#endif
