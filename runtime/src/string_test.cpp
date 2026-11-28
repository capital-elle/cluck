#include "array.h"
#include "array_internal.h"
#include "clu_string.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <string>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
std::string elements_of(const cluck::RuntimeArray *array)
{
    return std::string(static_cast<const char *>(array->elements),
                       static_cast<size_t>(array->size));
}
} // namespace

TEST(StringRuntimeTest, S2acCopiesEveryByteIntoAnArrayFromOne)
{
    const std::string text("a\0b\xff", 4);
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(make(text)));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 4);
    EXPECT_EQ(array->elem_size, 1);
    EXPECT_EQ(elements_of(array), text);
}

TEST(StringRuntimeTest, S2acOfTheEmptyStringIsAnEmptyArray)
{
    const auto *empty = make("");
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(empty));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 0);
    EXPECT_EQ(array->elem_size, 1);
    // Arrays are mutable, so each call must return a new one.
    EXPECT_NE(cluck::test::string_s2ac(empty), array);
}

TEST(StringRuntimeTest, Ac2sIgnoresTheLowBound)
{
    void *array = cluck::test::array_create(-3, 1);
    for (char c : std::string("x\0y", 3)) {
        cluck::test::array_constructor_addh(array, static_cast<uint8_t>(c));
    }
    EXPECT_EQ(text_of(cluck::test::string_ac2s(array)), std::string("x\0y", 3));
    EXPECT_EQ(text_of(cluck::test::string_ac2s(cluck::test::array_create(5, 1))), "");
}

TEST(StringRuntimeTest, StringsDoNotShareStorageWithArrays)
{
    const auto *string = make("ab");
    void *array = cluck::test::string_s2ac(string);
    cluck::test::array_constructor_addh(array, 'c');
    static_cast<uint8_t *>(static_cast<cluck::RuntimeArray *>(array)->elements)[0] = 'z';
    EXPECT_EQ(text_of(string), "ab");

    const void *copy = cluck::test::string_ac2s(array);
    cluck::test::array_constructor_addh(array, 'd');
    EXPECT_EQ(text_of(copy), "zbc");
}

TEST(StringRuntimeTest, StringsComeFromTheCollector)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    const auto *string = make("abc");
    EXPECT_EQ(gc_kind(string), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_ac2s(cluck::test::string_s2ac(string))), GcKind::PointerFree);
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(string));
    EXPECT_EQ(gc_kind(array), GcKind::Scanned);
    EXPECT_EQ(gc_kind(array->elements), GcKind::PointerFree);
}

#if GTEST_HAS_DEATH_TEST
TEST(StringRuntimeDeathTest, Ac2sOfAWideArrayAborts)
{
    EXPECT_DEATH(cluck::test::string_ac2s(cluck::test::array_create(1, 8)), "array of one-byte elements");
}
#endif
