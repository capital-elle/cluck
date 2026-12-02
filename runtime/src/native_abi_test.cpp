#include "test_gc.h"
#include "test_strings.h"

#include <clu/abi.h>
#include <gtest/gtest.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <limits>
#include <string>

using cluck::test::GcKind;
using cluck::test::gc_kind;
using cluck::test::text_of;

// The example in cluck_internals/native-abi.md, which abi_tests/native_abi_header.c holds.
extern "C" clu_status env_get(clu_slot *out, const clu_string *name);
extern "C" clu_status log_open(clu_slot *out, const clu_string *path);
extern "C" clu_status log_close(clu_slot *out, clu_foreign *object);

namespace
{
clu_string *string_of(const std::string &text)
{
    return clu_string_new(text.data(), text.size());
}

std::string text_of_string(const clu_string *string)
{
    return std::string(reinterpret_cast<const char *>(clu_string_bytes(string)),
                       clu_string_size(string));
}

int destroy_calls = 0;
void *destroyed_payload = nullptr;

void record_destroy(void *payload)
{
    ++destroy_calls;
    destroyed_payload = payload;
}

const clu_foreign_type counted_type = {"counted", record_destroy};
const clu_foreign_type plain_type = {"plain", nullptr};
} // namespace

TEST(NativeAbiTest, FailStoresTheMessage)
{
    clu_slot out[1] = {};
    clu_string *message = string_of("broken");
    EXPECT_EQ(clu_fail(out, message), CLU_FAILURE);
    EXPECT_EQ(out[0].p, message);
}

TEST(NativeAbiTest, FailWithoutAMessageIsOutOfMemory)
{
    clu_slot out[1] = {};
    EXPECT_EQ(clu_fail(out, nullptr), CLU_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "out of memory");
}

TEST(NativeAbiTest, NewStringCopiesEveryByte)
{
    const std::string text("a\0\xff", 3);
    clu_string *string = string_of(text);
    ASSERT_NE(string, nullptr);
    EXPECT_EQ(clu_string_size(string), 3u);
    EXPECT_EQ(text_of_string(string), text);
    EXPECT_EQ(gc_kind(string), GcKind::PointerFree);
    EXPECT_EQ(clu_string_size(clu_string_new(nullptr, 0)), 0u);
}

TEST(NativeAbiTest, NewStringRejectsASizeNoStringCanHold)
{
    const char byte = 'x';
    EXPECT_EQ(clu_string_new(&byte, std::numeric_limits<size_t>::max()), nullptr);
}

TEST(NativeAbiTest, CStringIsATerminatedCopy)
{
    clu_slot out[1] = {};
    const clu_string *string = string_of("abc");
    const char *cstr = nullptr;
    ASSERT_EQ(clu_string_cstr(out, string, &cstr), CLU_NORMAL);
    EXPECT_STREQ(cstr, "abc");
    EXPECT_NE(static_cast<const void *>(cstr), clu_string_bytes(string));
    EXPECT_EQ(gc_kind(cstr), GcKind::PointerFree);

    ASSERT_EQ(clu_string_cstr(out, string_of(""), &cstr), CLU_NORMAL);
    EXPECT_STREQ(cstr, "");
}

TEST(NativeAbiTest, CStringRejectsANulByte)
{
    clu_slot out[1] = {};
    const char *cstr = nullptr;
    EXPECT_EQ(clu_string_cstr(out, string_of(std::string("a\0b", 3)), &cstr), CLU_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "string contains a NUL byte");
}

TEST(NativeAbiTest, AllocIsZeroedAlignedAndScanned)
{
    auto *memory = static_cast<const unsigned char *>(clu_alloc(64));
    ASSERT_NE(memory, nullptr);
    EXPECT_EQ(reinterpret_cast<uintptr_t>(memory) % alignof(std::max_align_t), 0u);
    for (size_t i = 0; i < 64; ++i) {
        EXPECT_EQ(memory[i], 0) << "byte " << i;
    }
    EXPECT_EQ(gc_kind(memory), GcKind::Scanned);
}

TEST(NativeAbiTest, RootHoldsItsValueInUncollectableMemory)
{
    clu_string *value = string_of("kept");
    clu_root *root = clu_root_new(value);
    ASSERT_NE(root, nullptr);
    EXPECT_EQ(gc_kind(root), GcKind::Uncollectable);
    EXPECT_EQ(clu_root_get(root), value);
    clu_root_free(root);
    clu_root_free(nullptr);
}

TEST(NativeAbiTest, ForeignObjectHoldsItsPayload)
{
    void *payload = clu_alloc(16);
    clu_foreign *object = clu_foreign_new(&plain_type, payload);
    ASSERT_NE(object, nullptr);
    EXPECT_EQ(clu_foreign_payload(object, &plain_type), payload);
    EXPECT_EQ(gc_kind(object), GcKind::Scanned);
}

// Waiting for the collector to run destroy would depend on conservative stack
// scanning, so these read back the finalizer that clu_foreign_new registered.
TEST(NativeAbiTest, ForeignObjectRegistersDestroyAsItsFinalizer)
{
    void *payload = clu_alloc(16);
    clu_foreign *object = clu_foreign_new(&counted_type, payload);
    ASSERT_NE(object, nullptr);

    GC_finalization_proc finalizer = nullptr;
    void *data = nullptr;
    GC_register_finalizer(object, nullptr, nullptr, &finalizer, &data);
    ASSERT_NE(finalizer, nullptr);

    destroy_calls = 0;
    finalizer(object, data);
    EXPECT_EQ(destroy_calls, 1);
    EXPECT_EQ(destroyed_payload, payload);
}

TEST(NativeAbiTest, ForeignObjectWithoutDestroyHasNoFinalizer)
{
    clu_foreign *object = clu_foreign_new(&plain_type, clu_alloc(16));
    ASSERT_NE(object, nullptr);

    GC_finalization_proc finalizer = nullptr;
    void *data = nullptr;
    GC_register_finalizer(object, nullptr, nullptr, &finalizer, &data);
    EXPECT_EQ(finalizer, nullptr);
}

#if GTEST_HAS_DEATH_TEST
TEST(NativeAbiDeathTest, PanicPrintsItsMessageAndAborts)
{
    EXPECT_DEATH(clu_panic("corrupt state"), "cluck: native panic: corrupt state");
}

TEST(NativeAbiDeathTest, ForeignTypeMismatchPanics)
{
    clu_foreign *object = clu_foreign_new(&plain_type, clu_alloc(16));
    EXPECT_DEATH(clu_foreign_payload(object, &counted_type),
                 "cluck: native panic: foreign type mismatch: expected counted, got plain");
}

TEST(NativeAbiDeathTest, NullArgumentsPanic)
{
    EXPECT_DEATH(clu_root_new(nullptr), "cluck: native panic: clu_root_new: null value");
    EXPECT_DEATH(clu_foreign_new(&plain_type, nullptr),
                 "cluck: native panic: clu_foreign_new: null payload");
    EXPECT_DEATH(clu_foreign_new(nullptr, clu_alloc(16)),
                 "cluck: native panic: clu_foreign_new: null type");
}
#endif

TEST(NativeAbiExampleTest, EnvGetReturnsTheValue)
{
    ASSERT_EQ(setenv("CLUCK_NATIVE_ABI_TEST", "a value", 1), 0);
    clu_slot out[1] = {};
    ASSERT_EQ(env_get(out, string_of("CLUCK_NATIVE_ABI_TEST")), CLU_NORMAL);
    EXPECT_EQ(text_of(out[0].p), "a value");
}

TEST(NativeAbiExampleTest, EnvGetSignalsNotFound)
{
    ASSERT_EQ(unsetenv("CLUCK_NATIVE_ABI_TEST_UNSET"), 0);
    clu_slot out[1] = {};
    EXPECT_EQ(env_get(out, string_of("CLUCK_NATIVE_ABI_TEST_UNSET")), CLU_FIRST_SIGNAL);
}

TEST(NativeAbiExampleTest, EnvGetFailsOnANameWithANulByte)
{
    clu_slot out[1] = {};
    EXPECT_EQ(env_get(out, string_of(std::string("PATH\0X", 6))), CLU_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "string contains a NUL byte");
}

namespace
{
// A directory only this test run uses, so that runs sharing a temporary
// directory, such as a gcc and a clang build, can't remove each other's files.
class PrivateDirectory
{
  public:
    PrivateDirectory()
    {
        std::string pattern =
            (std::filesystem::path(testing::TempDir()) / "cluck_native_abi_XXXXXX").string();
        if (mkdtemp(pattern.data()) != nullptr) {
            path_ = pattern;
        }
    }

    ~PrivateDirectory()
    {
        if (!path_.empty()) {
            std::filesystem::remove_all(path_);
        }
    }

    const std::filesystem::path &path() const
    {
        return path_;
    }

  private:
    std::filesystem::path path_;
};
} // namespace

TEST(NativeAbiExampleTest, LogOpensAndClosesAFile)
{
    const PrivateDirectory directory;
    ASSERT_FALSE(directory.path().empty());
    const std::filesystem::path path = directory.path() / "test.log";

    clu_slot out[1] = {};
    ASSERT_EQ(log_open(out, string_of(path.string())), CLU_NORMAL);
    auto *log = static_cast<clu_foreign *>(out[0].p);
    EXPECT_TRUE(std::filesystem::exists(path));
    EXPECT_EQ(log_close(out, log), CLU_NORMAL);
    EXPECT_EQ(log_close(out, log), CLU_NORMAL);
}

TEST(NativeAbiExampleTest, LogSignalsCantOpenWithTheReason)
{
    const PrivateDirectory directory;
    ASSERT_FALSE(directory.path().empty());
    const std::filesystem::path path = directory.path() / "missing" / "test.log";

    clu_slot out[1] = {};
    ASSERT_EQ(log_open(out, string_of(path.string())), CLU_FIRST_SIGNAL);
    EXPECT_EQ(text_of(out[0].p), std::strerror(ENOENT));
}
