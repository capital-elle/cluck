#include "istream.h"
#include "array_internal.h"
#include "date.h"
#include "file_name.h"
#include "stream.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <sys/resource.h>
#include <unistd.h>

#include <bit>
#include <csignal>
#include <cstdlib>
#include <fstream>
#include <string>

namespace
{
using cluck::test::gc_kind;
using cluck::test::GcKind;
using cluck::test::make;
using cluck::test::normal;
using cluck::test::text_of;

class Image : public testing::Test
{
protected:
    char path[40] = "/tmp/cluck-image-XXXXXX";
    void *name = nullptr;
    void *stream = nullptr;
    clu_slot out{};

    void SetUp() override
    {
        // GoogleTest allocates the fixture outside the collector's heap.
        GC_add_roots(this, this + 1);
        int fd = mkstemp(path);
        ASSERT_NE(fd, -1);
        close(fd);
        ASSERT_EQ(CLU_RT_file_name_parse(&out, make(path)), CLU_NORMAL);
        name = out.p;
    }

    void shut()
    {
        if (stream) {
            EXPECT_EQ(CLU_RT_stream_close(&out, stream), CLU_NORMAL);
            stream = nullptr;
        }
    }

    void TearDown() override
    {
        shut();
        unlink(path);
        GC_remove_roots(this, this + 1);
    }

    void open(const char *mode)
    {
        shut();
        stream = normal([&](clu_slot *slot) {
            return CLU_RT_istream_open(slot, name, make(mode));
        }).p;
    }

    void malformed(const std::string &bytes)
    {
        shut();
        std::ofstream(path, std::ios::binary) << "CLUCKIM\1" << bytes;
        open("read");
    }
};

TEST_F(Image, ModesHeaderAndPosition)
{
    ASSERT_EQ(CLU_RT_istream_open(&out, name, make("r")), 2u);
    EXPECT_EQ(text_of(out.p), "bad access mode");
    std::ofstream(path) << "plain text";
    for (auto mode : {"read", "append"}) {
        ASSERT_EQ(CLU_RT_istream_open(&out, name, make(mode)), 2u);
        EXPECT_EQ(text_of(out.p), "wrong file type");
    }
    EXPECT_EQ(std::ifstream(path).peek(), 'p');
    unlink(path);
    open("append");
    EXPECT_EQ(gc_kind(stream), GcKind::Scanned);
    EXPECT_EQ(CLU_RT_int_decode(&out, stream), 3u);
    EXPECT_EQ(CLU_RT_istream_reset(&out, stream), 2u);
    ASSERT_EQ(CLU_RT_int_encode(&out, 42, stream), CLU_NORMAL);
    EXPECT_EQ(CLU_RT_istream_open(&out, name, make("append")), 2u);
    open("append");
    ASSERT_EQ(CLU_RT_int_encode(&out, -9, stream), CLU_NORMAL);
    open("read");
    EXPECT_EQ(CLU_RT_int_encode(&out, 0, stream), 2u);
    ASSERT_EQ(CLU_RT_istream_empty(&out, stream), CLU_NORMAL);
    EXPECT_FALSE(out.b);
    for (auto expected : {42, -9}) {
        ASSERT_EQ(CLU_RT_int_decode(&out, stream), CLU_NORMAL);
        EXPECT_EQ(out.i, expected);
    }
    ASSERT_EQ(CLU_RT_istream_empty(&out, stream), CLU_NORMAL);
    EXPECT_TRUE(out.b);
    EXPECT_EQ(CLU_RT_int_decode(&out, stream), 2u);
    ASSERT_EQ(CLU_RT_istream_reset(&out, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_int_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(out.i, 42);
    ASSERT_EQ(CLU_RT_stream_close(&out, stream), CLU_NORMAL);
    EXPECT_EQ(CLU_RT_istream_reset(&out, stream), 2u);
    EXPECT_EQ(CLU_RT_int_decode(&out, stream), 3u);
}

TEST_F(Image, AppendInitializesAnEmptyFileButRejectsAPartialHeader)
{
    ASSERT_EQ(CLU_RT_istream_open(&out, name, make("read")), 2u);
    EXPECT_EQ(text_of(out.p), "wrong file type");
    open("append");
    ASSERT_EQ(CLU_RT_int_encode(&out, 24, stream), CLU_NORMAL);
    open("read");
    ASSERT_EQ(CLU_RT_int_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(out.i, 24);
    shut();
    std::ofstream(path) << "CLU";
    ASSERT_EQ(CLU_RT_istream_open(&out, name, make("append")), 2u);
    EXPECT_EQ(text_of(out.p), "wrong file type");
}

TEST_F(Image, ScalarsAndLibraryValues)
{
    open("write");
    GC_gcollect();
    const std::string bytes("a\0\xff", 3);
    ASSERT_EQ(CLU_RT_date_create_with_fold(&out, 3, 11, 2024, 1, 30, 0,
                                           make("America/New_York"), 1), CLU_NORMAL);
    void *date = out.p;
    ASSERT_EQ(CLU_RT_null_encode(&out, false, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_char_encode(&out, 255, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_bool_encode(&out, true, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_int_encode(&out, INT64_MIN, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_real_encode(&out, -0.0, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_string_encode(&out, make(bytes), stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_file_name_encode(&out, name, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_date_encode(&out, date, stream), CLU_NORMAL);
    open("read");
    ASSERT_EQ(CLU_RT_null_decode(&out, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_char_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(out.b, 255);
    ASSERT_EQ(CLU_RT_bool_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(out.b, 1);
    ASSERT_EQ(CLU_RT_int_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(out.i, INT64_MIN);
    ASSERT_EQ(CLU_RT_real_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(std::bit_cast<uint64_t>(out.r), std::bit_cast<uint64_t>(-0.0));
    ASSERT_EQ(CLU_RT_string_decode(&out, stream), CLU_NORMAL);
    EXPECT_EQ(gc_kind(out.p), GcKind::PointerFree);
    EXPECT_EQ(text_of(out.p), bytes);
    ASSERT_EQ(CLU_RT_file_name_decode(&out, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_file_name_equal(&out, name, out.p), CLU_NORMAL);
    EXPECT_TRUE(out.b);
    ASSERT_EQ(CLU_RT_date_decode(&out, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_date_equal(&out, date, out.p), CLU_NORMAL);
    EXPECT_TRUE(out.b);
}

TEST_F(Image, BadFormatIsDistinctFromEndOfFile)
{
    malformed("\3\1");
    ASSERT_EQ(CLU_RT_int_decode(&out, stream), 3u);
    EXPECT_EQ(text_of(out.p), "bad format");
    malformed("\3");
    EXPECT_EQ(CLU_RT_real_decode(&out, stream), 3u);
    malformed("\4" + std::string(8, '\xff'));
    EXPECT_EQ(CLU_RT_real_decode(&out, stream), 3u);
    malformed("\4\1" + std::string(7, 0));
    EXPECT_EQ(CLU_RT_real_decode(&out, stream), 3u);
    malformed("\7\1" + std::string(8, 0));
    EXPECT_EQ(CLU_RT_file_name_decode(&out, stream), 3u);
    malformed("\2\2");
    EXPECT_EQ(CLU_RT_bool_decode(&out, stream), 3u);
    malformed("\6" + std::string(8, '\xff'));
    EXPECT_EQ(CLU_RT_string_decode(&out, stream), 3u);
    malformed(std::string("\6\3\0\0\0\0\0\0\0ab", 11));
    EXPECT_EQ(CLU_RT_string_decode(&out, stream), 3u);
}

TEST_F(Image, SparseFileDoesNotBypassAllocationLimit)
{
    std::ofstream(path, std::ios::binary) << "CLUCKIM\1\6" << std::string(3, 0)
                                         << '\x08' << std::string(4, 0);
    ASSERT_EQ(truncate(path, 17 + 128 * 1024 * 1024), 0);
    open("read");
    ASSERT_EQ(CLU_RT_string_decode(&out, stream), 3u);
    EXPECT_EQ(text_of(out.p), "bad format");
}

TEST_F(Image, ResetWriteDiscardsStaleSuffixAndPreservesHeader)
{
    open("write");
    ASSERT_EQ(CLU_RT_string_encode(&out, make("fondue"), stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_istream_reset(&out, stream), CLU_NORMAL);
    ASSERT_EQ(CLU_RT_int_encode(&out, -2, stream), CLU_NORMAL);
    shut();
    std::ifstream file(path, std::ios::binary);
    EXPECT_EQ(std::string(std::istreambuf_iterator<char>(file), {}),
              "CLUCKIM\1\3\xfe" + std::string(7, '\xff'));
}

#if GTEST_HAS_DEATH_TEST
using ImageDeathTest = Image;

TEST_F(ImageDeathTest, ResetDiscardsBufferedOutputAfterAWriteFailure)
{
    ASSERT_EXIT(
        {
            open("write");
            rlimit limit{};
            if (getrlimit(RLIMIT_FSIZE, &limit) != 0) {
                std::_Exit(1);
            }
            limit.rlim_cur = 4096;
            if (setrlimit(RLIMIT_FSIZE, &limit) != 0) {
                std::_Exit(2);
            }
            std::signal(SIGXFSZ, SIG_IGN);
            uint32_t status = CLU_NORMAL;
            for (int i = 0; i < 100000 && status == CLU_NORMAL; ++i) {
                status = CLU_RT_int_encode(&out, i, stream);
            }
            if (status != CLU_FIRST_SIGNAL) {
                std::_Exit(3);
            }
            CLU_RT_int_encode(&out, 1, stream);
            std::signal(SIGXFSZ, SIG_DFL);
            if (CLU_RT_istream_reset(&out, stream) != CLU_NORMAL ||
                CLU_RT_int_encode(&out, 24, stream) != CLU_NORMAL ||
                CLU_RT_stream_close(&out, stream) != CLU_NORMAL) {
                std::_Exit(4);
            }
            stream = nullptr;
            open("read");
            const bool ok = CLU_RT_int_decode(&out, stream) == CLU_NORMAL && out.i == 24 &&
                            CLU_RT_int_decode(&out, stream) == CLU_FIRST_SIGNAL;
            std::_Exit(ok ? 0 : 5);
        },
        testing::ExitedWithCode(0), "");
}
#endif

uint32_t encode_byte(clu_slot *out, cluck::Instance *inst, uint64_t value, uint64_t stream)
{
    if (inst->block) {
        cluck::test::array_remh(inst->block);
        inst->block = nullptr;
    }
    return CLU_RT_char_encode(out, value, reinterpret_cast<void *>(stream));
}

uint32_t decode_byte(clu_slot *out, cluck::Instance *, uint64_t stream)
{
    return CLU_RT_char_decode(out, reinterpret_cast<void *>(stream));
}

TEST_F(Image, ArrayCallbacksReadASnapshotAndReturnNarrowSlots)
{
    auto *source = cluck::test::array_create(-2, 1);
    cluck::test::array_addh(source, 1);
    cluck::test::array_addh(source, 255);
    cluck::Instance callback{}, owner{}, op{};
    callback.block = source;
    cluck::RoutineRecord encode{reinterpret_cast<const void *>(encode_byte), &callback};
    cluck::RoutineRecord decode{reinterpret_cast<const void *>(decode_byte), nullptr};
    cluck::Actual type{cluck::ActualKind::Type, reinterpret_cast<uintptr_t>(&CLU_RT_type_char)};
    owner.definition = &CLU_RT_definition_array;
    op.enclosing = &owner;
    op.actuals = &type;
    const cluck::RoutineRecord *ops[] = {&encode};
    op.operations = ops;
    open("write");
    ASSERT_EQ(CLU_RT_image_encode(&out, &op, reinterpret_cast<uintptr_t>(source),
                                  reinterpret_cast<uintptr_t>(stream)), CLU_NORMAL);
    open("read");
    ops[0] = &decode;
    ASSERT_EQ(CLU_RT_image_decode(&out, &op, reinterpret_cast<uintptr_t>(stream)), CLU_NORMAL);
    auto *a = static_cast<cluck::RuntimeArray *>(out.p);
    EXPECT_EQ(gc_kind(a), GcKind::Scanned);
    EXPECT_EQ(gc_kind(a->elements), GcKind::PointerFree);
    EXPECT_EQ(a->low, -2);
    EXPECT_EQ(a->size, 2);
    EXPECT_EQ(cluck::test::array_fetch(a, -1).b, 255);
    EXPECT_EQ(static_cast<cluck::RuntimeArray *>(source)->size, 1);

    const std::string prefix = "\x09" + std::string(8, 0);
    const std::string one = "\1" + std::string(7, 0);
    for (const auto &data : {prefix + std::string(8, '\xff'), prefix + one,
                             prefix + one + "\xff", prefix + one + "\3",
                             "\x09" + std::string(7, 0) + "\x80" + std::string(8, 0)}) {
        malformed(data);
        ASSERT_EQ(CLU_RT_image_decode(&out, &op, reinterpret_cast<uintptr_t>(stream)), 3u);
        EXPECT_EQ(text_of(out.p), "bad format");
    }
}

TEST_F(Image, UntrustedTagCannotSelectACallback)
{
    cluck::Instance owner{}, op{};
    owner.definition = &CLU_RT_definition_variant;
    owner.actual_count = 4;
    op.enclosing = &owner;
    malformed("\x0e\2" + std::string(7, 0) + "\xff");
    ASSERT_EQ(CLU_RT_image_decode(&out, &op, reinterpret_cast<uintptr_t>(stream)), 3u);
    EXPECT_EQ(text_of(out.p), "bad format");
}
} // namespace
