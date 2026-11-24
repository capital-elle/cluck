#include "array.h"
#include "array_internal.h"
#include "test_gc.h"
#include "test_ops.h"

#include <gtest/gtest.h>

#include <cstring>
#include <limits>
#include <utility>

TEST(ArrayTest, array_construct)
{
    uint8_t data[] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
    Array arr = __Array_construct(0, data, 10, sizeof(uint8_t));
    ASSERT_EQ(arr.low_bound, 0);
    ASSERT_EQ(arr.high_bound, 9);
    ASSERT_EQ(arr.capacity, 10);
    ASSERT_NE(arr.data, nullptr);
    uint8_t *data_ptr = static_cast<uint8_t *>(arr.data);
    ASSERT_EQ(data_ptr[0], 1);
    ASSERT_EQ(data_ptr[9], 10);
}

TEST(ArrayTest, ConstructedStorageKindFollowsElementWidth)
{
    using cluck::test::GcKind;
    using cluck::test::gc_kind;
    uint8_t bytes[] = {1, 2, 3};
    EXPECT_EQ(gc_kind(__Array_construct(0, bytes, 3, sizeof(uint8_t)).data), GcKind::PointerFree);
    void *words[] = {bytes, nullptr};
    EXPECT_EQ(gc_kind(__Array_construct(0, words, 2, sizeof(void *)).data), GcKind::Scanned);
}

TEST(ArrayDeathTest, ConstructByteCountOverflowAborts)
{
    uint64_t word = 0;
    const size_t len = std::numeric_limits<size_t>::max() / sizeof(word) + 1;
    EXPECT_DEATH(__Array_construct(0, &word, len, sizeof(word)), "byte count overflow");
}

namespace
{
cluck::RuntimeArray *create(int64_t low, int64_t width)
{
    return static_cast<cluck::RuntimeArray *>(cluck::test::array_create(low, width));
}

uint64_t word_at(const cluck::RuntimeArray *array, size_t position)
{
    uint64_t word;
    std::memcpy(&word, static_cast<const uint8_t *>(array->elements) + position * 8, sizeof(word));
    return word;
}
} // namespace

TEST(ArrayRuntimeTest, EmptyArraysRetainExplicitLowBounds)
{
    for (int64_t low :
         {int64_t{1}, int64_t{0}, int64_t{-7}, std::numeric_limits<int64_t>::min() + 1,
          std::numeric_limits<int64_t>::max()}) {
        for (int64_t width : {1, 8}) {
            const auto *array = create(low, width);
            EXPECT_EQ(array->low, low);
            EXPECT_EQ(array->size, 0);
            EXPECT_EQ(array->capacity, 0u);
            EXPECT_EQ(array->elem_size, width);
            EXPECT_EQ(array->elements, nullptr);
            EXPECT_EQ(array->low + array->size - 1, low - 1);
        }
    }
}

TEST(ArrayRuntimeTest, GrowthPreservesIdentityAndAppendOrder)
{
    for (int64_t width : {1, 8}) {
        auto *array = create(-17, width);
        size_t growths = 0;
        for (uint64_t i = 0; i < 100000; ++i) {
            const size_t old_capacity = array->capacity;
            ASSERT_EQ(cluck::test::array_addh(array, i), array);
            if (old_capacity != array->capacity) {
                ++growths;
            }
            ASSERT_GE(array->capacity, i + 1);
            ASSERT_EQ(array->size, static_cast<int64_t>(i + 1));
        }
        EXPECT_LE(growths, 18u);
        EXPECT_EQ(array->low, -17);
        EXPECT_EQ(array->low + array->size - 1, 99982);
        for (size_t i = 0; i < 100000; ++i) {
            if (width == 1) {
                ASSERT_EQ(static_cast<const uint8_t *>(array->elements)[i],
                          static_cast<uint8_t>(i));
            } else {
                ASSERT_EQ(word_at(array, i), i);
            }
        }
    }
}

TEST(ArrayRuntimeTest, ArraysComeFromTheCollector)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    // Eight-byte elements may be strings or arrays, so their storage must be
    // scanned; one-byte elements can never be pointers.
    for (auto [width, storage] : {std::pair{int64_t{1}, GcKind::PointerFree},
                                  std::pair{int64_t{8}, GcKind::Scanned}}) {
        auto *array = create(1, width);
        EXPECT_EQ(gc_kind(array), GcKind::Scanned);
        for (uint64_t i = 0; i < 100; ++i) {
            cluck::test::array_addh(array, i);
        }
        EXPECT_EQ(gc_kind(array->elements), storage) << "width " << width;
    }
}

TEST(ArrayRuntimeTest, IntWordsPreserveNegativeValues)
{
    auto *array = create(1, 8);
    const int64_t values[] = {-1, std::numeric_limits<int64_t>::min(), 42,
                              std::numeric_limits<int64_t>::max()};
    for (int64_t value : values) {
        cluck::test::array_addh(array, static_cast<uint64_t>(value));
    }
    for (size_t i = 0; i < 4; ++i) {
        EXPECT_EQ(word_at(array, i), static_cast<uint64_t>(values[i]));
    }
}

TEST(ArrayRuntimeTest, RealWordsPreserveExactBits)
{
    auto *array = create(1, 8);
    // Negative zero, quiet NaN with payload, signaling NaN with payload, 1.5.
    const uint64_t values[] = {0x8000000000000000ULL, 0x7ff80000000000e9ULL, 0x7ff0000000000001ULL,
                               0x3ff8000000000000ULL};
    for (uint64_t value : values) {
        cluck::test::array_addh(array, value);
    }
    for (size_t i = 0; i < 4; ++i) {
        EXPECT_EQ(word_at(array, i), values[i]);
    }
}

TEST(ArrayRuntimeTest, BoolCharAndNullUseLowOrderByte)
{
    // Separate arrays model bool, char and null instantiations.
    auto *bools = create(1, 1);
    cluck::test::array_addh(bools, 0);
    cluck::test::array_addh(bools, 1);
    EXPECT_EQ(static_cast<const uint8_t *>(bools->elements)[0], 0);
    EXPECT_EQ(static_cast<const uint8_t *>(bools->elements)[1], 1);

    auto *chars = create(-3, 1);
    cluck::test::array_addh(chars, 0xe9);
    // High bits must be discarded by value, not copied by address.
    cluck::test::array_addh(chars, 0x123456789abcdee9ULL);
    EXPECT_EQ(static_cast<const uint8_t *>(chars->elements)[0], 0xe9);
    EXPECT_EQ(static_cast<const uint8_t *>(chars->elements)[1], 0xe9);

    auto *nulls = create(1, 1);
    cluck::test::array_addh(nulls, 0);
    EXPECT_EQ(static_cast<const uint8_t *>(nulls->elements)[0], 0);
}

TEST(ArrayRuntimeTest, StringAndArrayWordsPreserveBorrowedPointers)
{
    const char *constant = "constant string";
    auto *strings = create(1, 8);
    const auto string_word = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(constant));
    cluck::test::array_addh(strings, string_word);
    EXPECT_EQ(word_at(strings, 0), string_word);
    EXPECT_STREQ(constant, "constant string");

    auto *arrays = create(1, 8);
    const auto array_word = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(strings));
    cluck::test::array_addh(arrays, array_word);
    EXPECT_EQ(word_at(arrays, 0), array_word);
    cluck::test::array_addh(strings, string_word);
    EXPECT_EQ(word_at(arrays, 0), array_word);
    EXPECT_EQ(strings->size, 2);
}

TEST(ArrayRuntimeTest, LargestHighBoundIsAllowed)
{
    auto *array = create(std::numeric_limits<int64_t>::max(), 8);
    EXPECT_EQ(cluck::test::array_addh(array, 42), array);
    EXPECT_EQ(array->size, 1);
    EXPECT_EQ(word_at(array, 0), 42u);
}

#if GTEST_HAS_DEATH_TEST
TEST(ArrayRuntimeDeathTest, InvalidElementSizesAbort)
{
    for (int64_t width : {-1, 0, 2, 4, 9}) {
        EXPECT_DEATH(cluck::test::array_create(1, width), "invalid elem_size");
    }
}

TEST(ArrayRuntimeDeathTest, EmptyHighBoundUnderflowAborts)
{
    EXPECT_DEATH(cluck::test::array_create(std::numeric_limits<int64_t>::min(), 8),
                 "high bound overflow");
}

TEST(ArrayRuntimeDeathTest, AppendedHighBoundOverflowAborts)
{
    auto *array = create(std::numeric_limits<int64_t>::max(), 8);
    cluck::test::array_addh(array, 1);
    EXPECT_DEATH(cluck::test::array_addh(array, 2), "high bound overflow");
}

TEST(ArrayRuntimeDeathTest, SizeOverflowAborts)
{
    // Synthetic private headers exercise otherwise unreachable allocation
    // sizes.
    cluck::RuntimeArray array{-1, std::numeric_limits<int64_t>::max(), 0, 8, nullptr};
    EXPECT_DEATH(cluck::test::array_addh(&array, 0), "size overflow");
}

TEST(ArrayRuntimeDeathTest, StorageByteCountOverflowAborts)
{
    cluck::RuntimeArray array{0, static_cast<int64_t>(std::numeric_limits<size_t>::max() / 8), 0, 8,
                              nullptr};
    EXPECT_DEATH(cluck::test::array_addh(&array, 0), "element storage size overflow");
}
#endif
