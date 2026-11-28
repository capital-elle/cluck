#include "array.h"
#include "array_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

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
            ASSERT_EQ(cluck::test::array_constructor_addh(array, i), array);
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
            cluck::test::array_constructor_addh(array, i);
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
        cluck::test::array_constructor_addh(array, static_cast<uint64_t>(value));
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
        cluck::test::array_constructor_addh(array, value);
    }
    for (size_t i = 0; i < 4; ++i) {
        EXPECT_EQ(word_at(array, i), values[i]);
    }
}

TEST(ArrayRuntimeTest, BoolCharAndNullUseLowOrderByte)
{
    // Separate arrays model bool, char and null instantiations.
    auto *bools = create(1, 1);
    cluck::test::array_constructor_addh(bools, 0);
    cluck::test::array_constructor_addh(bools, 1);
    EXPECT_EQ(static_cast<const uint8_t *>(bools->elements)[0], 0);
    EXPECT_EQ(static_cast<const uint8_t *>(bools->elements)[1], 1);

    auto *chars = create(-3, 1);
    cluck::test::array_constructor_addh(chars, 0xe9);
    // High bits must be discarded by value, not copied by address.
    cluck::test::array_constructor_addh(chars, 0x123456789abcdee9ULL);
    EXPECT_EQ(static_cast<const uint8_t *>(chars->elements)[0], 0xe9);
    EXPECT_EQ(static_cast<const uint8_t *>(chars->elements)[1], 0xe9);

    auto *nulls = create(1, 1);
    cluck::test::array_constructor_addh(nulls, 0);
    EXPECT_EQ(static_cast<const uint8_t *>(nulls->elements)[0], 0);
}

TEST(ArrayRuntimeTest, StringAndArrayWordsPreserveBorrowedPointers)
{
    const char *constant = "constant string";
    auto *strings = create(1, 8);
    const auto string_word = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(constant));
    cluck::test::array_constructor_addh(strings, string_word);
    EXPECT_EQ(word_at(strings, 0), string_word);
    EXPECT_STREQ(constant, "constant string");

    auto *arrays = create(1, 8);
    const auto array_word = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(strings));
    cluck::test::array_constructor_addh(arrays, array_word);
    EXPECT_EQ(word_at(arrays, 0), array_word);
    cluck::test::array_constructor_addh(strings, string_word);
    EXPECT_EQ(word_at(arrays, 0), array_word);
    EXPECT_EQ(strings->size, 2);
}

TEST(ArrayRuntimeTest, LargestHighBoundIsAllowed)
{
    auto *array = create(std::numeric_limits<int64_t>::max(), 8);
    EXPECT_EQ(cluck::test::array_constructor_addh(array, 42), array);
    EXPECT_EQ(array->size, 1);
    EXPECT_EQ(word_at(array, 0), 42u);
}

TEST(ArrayRuntimeTest, NewIsCreateWithLowBoundOne)
{
    for (int64_t width : {1, 8}) {
        const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_new(width));
        EXPECT_EQ(array->low, 1);
        EXPECT_EQ(array->size, 0);
        EXPECT_EQ(array->elem_size, width);
    }
}

TEST(ArrayRuntimeTest, PredictReservesRoomForTheAppends)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    for (auto [width, storage] : {std::pair{int64_t{1}, GcKind::PointerFree},
                                  std::pair{int64_t{8}, GcKind::Scanned}}) {
        auto *array =
            static_cast<cluck::RuntimeArray *>(cluck::test::array_predict(-5, 1000, width));
        EXPECT_EQ(array->low, -5);
        EXPECT_EQ(array->size, 0);
        EXPECT_EQ(array->elem_size, width);
        EXPECT_EQ(gc_kind(array->elements), storage) << "width " << width;
        const void *elements = array->elements;
        for (uint64_t i = 0; i < 1000; ++i) {
            cluck::test::array_constructor_addh(array, i);
        }
        EXPECT_EQ(array->elements, elements);
    }
}

TEST(ArrayRuntimeTest, PredictWithoutAddhsReservesNothing)
{
    // A negative size predicts addl's, which don't exist yet.
    for (int64_t size : {int64_t{0}, int64_t{-10}}) {
        const auto *array =
            static_cast<cluck::RuntimeArray *>(cluck::test::array_predict(1, size, 8));
        EXPECT_EQ(array->size, 0);
        EXPECT_EQ(array->capacity, 0u);
        EXPECT_EQ(array->elements, nullptr);
    }
}

TEST(ArrayRuntimeTest, PredictIsOnlyAHint)
{
    // Storage this big can't be allocated, but predict must still give back
    // an empty array rather than fail.
    const auto *array = static_cast<cluck::RuntimeArray *>(
        cluck::test::array_predict(1, std::numeric_limits<int64_t>::max(), 8));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 0);
}

TEST(ArrayRuntimeTest, FillRepeatsTheElement)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    auto *words = static_cast<cluck::RuntimeArray *>(
        cluck::test::array_fill(-2, 5, 0x8000000000000001ULL, 8));
    EXPECT_EQ(words->low, -2);
    EXPECT_EQ(words->size, 5);
    EXPECT_EQ(gc_kind(words->elements), GcKind::Scanned);
    for (size_t i = 0; i < 5; ++i) {
        EXPECT_EQ(word_at(words, i), 0x8000000000000001ULL);
    }

    // High bits must be discarded by value, not copied by address.
    auto *bytes = static_cast<cluck::RuntimeArray *>(
        cluck::test::array_fill(1, 3, 0x123456789abcdee9ULL, 1));
    EXPECT_EQ(bytes->size, 3);
    EXPECT_EQ(gc_kind(bytes->elements), GcKind::PointerFree);
    for (size_t i = 0; i < 3; ++i) {
        EXPECT_EQ(static_cast<const uint8_t *>(bytes->elements)[i], 0xe9);
    }

    cluck::test::array_constructor_addh(bytes, 'x');
    EXPECT_EQ(bytes->size, 4);
    EXPECT_EQ(static_cast<const uint8_t *>(bytes->elements)[3], 'x');
}

TEST(ArrayRuntimeTest, FillWithSizeZeroIsEmpty)
{
    const auto *array =
        static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(7, 0, 42, 8));
    EXPECT_EQ(array->low, 7);
    EXPECT_EQ(array->size, 0);
}

TEST(ArrayRuntimeTest, FillAllowsEveryLegalHighBound)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    const auto *top = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(max - 1, 2, 0, 1));
    EXPECT_EQ(top->low + (top->size - 1), max);
    const auto *bottom = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(min, 1, 0, 1));
    EXPECT_EQ(bottom->low, min);
    EXPECT_EQ(bottom->size, 1);
}

namespace
{
// Run `call`, check that it signals failure, and return the message.
template <typename Call> const void *failure_of(Call call)
{
    clu_slot out[1] = {};
    EXPECT_EQ(call(out), CLU_RT_FAILURE);
    return out[0].p;
}
} // namespace

TEST(ArrayRuntimeTest, CreatingAnArrayWithAnIllegalHighBoundSignalsFailure)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    const void *create_message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_create(out, min, 8); });
    EXPECT_EQ(cluck::test::text_of(create_message), "high bound overflow");
    // The message is built once at start-up, so signalling allocates nothing.
    EXPECT_EQ(failure_of([&](clu_slot *out) { return CLU_RT_array_create(out, min, 1); }),
              create_message);
    EXPECT_EQ(failure_of([&](clu_slot *out) { return CLU_RT_array_predict(out, min, 4, 8); }),
              create_message);
    EXPECT_EQ(failure_of([&](clu_slot *out) { return CLU_RT_array_fill(out, min, 0, 0, 8); }),
              create_message);
    EXPECT_EQ(failure_of([&](clu_slot *out) { return CLU_RT_array_fill(out, max, 2, 0, 1); }),
              create_message);
}

TEST(ArrayRuntimeTest, AppendingPastTheLargestHighBoundSignalsFailure)
{
    auto *array = create(std::numeric_limits<int64_t>::max(), 8);
    cluck::test::array_constructor_addh(array, 1);
    const void *message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_constructor_addh(out, array, 2); });
    EXPECT_EQ(cluck::test::text_of(message), "high bound overflow");
    EXPECT_EQ(array->size, 1);
    EXPECT_EQ(word_at(array, 0), 1u);
}

TEST(ArrayRuntimeTest, AppendingPastTheLargestSizeSignalsFailure)
{
    // Synthetic private headers exercise otherwise unreachable allocation
    // sizes.
    const int64_t max = std::numeric_limits<int64_t>::max();
    cluck::RuntimeArray array{-1, max, 0, 8, nullptr};
    const void *message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_constructor_addh(out, &array, 0); });
    EXPECT_EQ(cluck::test::text_of(message), "size overflow");
    EXPECT_EQ(failure_of([&](clu_slot *out) {
                  return CLU_RT_array_constructor_addh(out, &array, 0);
              }),
              message);
    EXPECT_EQ(array.size, max);
}

// The size is a legal int, but its storage can't exist, as in fill.
TEST(ArrayRuntimeTest, AppendingPastTheLargestStorageIsOutOfMemory)
{
    const auto size = static_cast<int64_t>(std::numeric_limits<size_t>::max() / 8);
    cluck::RuntimeArray array{0, size, 0, 8, nullptr};
    const void *message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_constructor_addh(out, &array, 0); });
    EXPECT_EQ(cluck::test::text_of(message), "out of memory");
    EXPECT_EQ(array.size, size);
}

TEST(ArrayRuntimeTest, FetchReadsTheElementAtEachIndex)
{
    auto *words = create(-2, 8);
    const uint64_t values[] = {0x8000000000000001ULL, 0, 42};
    for (uint64_t value : values) {
        cluck::test::array_constructor_addh(words, value);
    }
    for (int64_t index = -2; index <= 0; ++index) {
        EXPECT_EQ(static_cast<uint64_t>(cluck::test::array_fetch(words, index).i),
                  values[index + 2]);
    }

    auto *bytes = create(1, 1);
    cluck::test::array_constructor_addh(bytes, 'a');
    cluck::test::array_constructor_addh(bytes, 0xe9);
    EXPECT_EQ(cluck::test::array_fetch(bytes, 1).b, 'a');
    EXPECT_EQ(cluck::test::array_fetch(bytes, 2).b, 0xe9);
}

TEST(ArrayRuntimeTest, BottomAndTopAreTheElementsAtLowAndHigh)
{
    auto *words = create(5, 8);
    cluck::test::array_constructor_addh(words, 10);
    EXPECT_EQ(cluck::test::array_bottom(words).i, 10);
    EXPECT_EQ(cluck::test::array_top(words).i, 10);
    cluck::test::array_constructor_addh(words, 20);
    cluck::test::array_constructor_addh(words, 30);
    EXPECT_EQ(cluck::test::array_bottom(words).i, 10);
    EXPECT_EQ(cluck::test::array_top(words).i, 30);

    auto *bytes = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(0, 2, 1, 1));
    cluck::test::array_store(bytes, 1, 0);
    EXPECT_EQ(cluck::test::array_bottom(bytes).b, 1);
    EXPECT_EQ(cluck::test::array_top(bytes).b, 0);
}

TEST(ArrayRuntimeTest, StoreReplacesOnlyTheElementAtTheIndex)
{
    auto *words = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(-1, 3, 7, 8));
    const void *elements = words->elements;
    cluck::test::array_store(words, 0, 0xfff8000000000000ULL);
    EXPECT_EQ(word_at(words, 0), 7u);
    EXPECT_EQ(word_at(words, 1), 0xfff8000000000000ULL);
    EXPECT_EQ(word_at(words, 2), 7u);
    EXPECT_EQ(words->size, 3);
    EXPECT_EQ(words->elements, elements);

    // High bits must be discarded by value, not copied by address.
    auto *bytes = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 3, 'x', 1));
    cluck::test::array_store(bytes, 3, 0x123456789abcdee9ULL);
    EXPECT_EQ(static_cast<const uint8_t *>(bytes->elements)[0], 'x');
    EXPECT_EQ(static_cast<const uint8_t *>(bytes->elements)[1], 'x');
    EXPECT_EQ(static_cast<const uint8_t *>(bytes->elements)[2], 0xe9);
}

TEST(ArrayRuntimeTest, IndexesReachBothEndsOfTheIntRange)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    auto *top = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(max - 1, 2, 0, 8));
    cluck::test::array_store(top, max, 9);
    EXPECT_EQ(cluck::test::array_fetch(top, max).i, 9);
    EXPECT_EQ(cluck::test::array_top(top).i, 9);

    auto *bottom = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(min, 2, 0, 8));
    cluck::test::array_store(bottom, min, 4);
    EXPECT_EQ(cluck::test::array_fetch(bottom, min).i, 4);
    EXPECT_EQ(cluck::test::array_bottom(bottom).i, 4);
}

#if GTEST_HAS_DEATH_TEST
TEST(ArrayRuntimeDeathTest, InvalidElementSizesAbort)
{
    for (int64_t width : {-1, 0, 2, 4, 9}) {
        EXPECT_DEATH(cluck::test::array_create(1, width), "invalid elem_size");
    }
}

TEST(ArrayRuntimeDeathTest, CreationRejectsInvalidElementSizes)
{
    clu_slot out[1];
    for (int64_t width : {-1, 0, 2, 4, 9}) {
        EXPECT_DEATH(CLU_RT_array_new(out, width), "invalid elem_size");
        EXPECT_DEATH(CLU_RT_array_predict(out, 1, 4, width), "invalid elem_size");
        EXPECT_DEATH(CLU_RT_array_fill(out, 1, 4, 0, width), "invalid elem_size");
    }
}

TEST(ArrayRuntimeDeathTest, AccessOutsideTheBoundsAborts)
{
    clu_slot out[1];
    auto *array = create(-1, 8);
    cluck::test::array_constructor_addh(array, 1);
    cluck::test::array_constructor_addh(array, 2);
    for (int64_t index : {int64_t{-2}, int64_t{1}}) {
        EXPECT_DEATH(CLU_RT_array_fetch(out, array, index), "fetch: bounds");
        EXPECT_DEATH(CLU_RT_array_store(out, array, index, 0), "store: bounds");
    }

    auto *empty = create(1, 1);
    EXPECT_DEATH(CLU_RT_array_bottom(out, empty), "bottom: bounds");
    EXPECT_DEATH(CLU_RT_array_top(out, empty), "top: bounds");
}

// Subtracting Low from an index, or adding Size to Low, would overflow here.
TEST(ArrayRuntimeDeathTest, BoundsChecksDontOverflowAtTheEndsOfTheIntRange)
{
    clu_slot out[1];
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    auto *bottom = cluck::test::array_fill(min, 1, 0, 8);
    EXPECT_DEATH(CLU_RT_array_fetch(out, bottom, max), "fetch: bounds");
    auto *top = cluck::test::array_fill(max, 1, 0, 8);
    EXPECT_DEATH(CLU_RT_array_fetch(out, top, min), "fetch: bounds");
}

TEST(ArrayRuntimeDeathTest, FillWithANegativeSizeAborts)
{
    clu_slot out[1];
    for (int64_t size : {int64_t{-1}, std::numeric_limits<int64_t>::min()}) {
        EXPECT_DEATH(CLU_RT_array_fill(out, 1, size, 0, 8), "fill: negative_size");
    }
    // No array has low bound INT64_MIN and size -1, but the size is reported.
    EXPECT_DEATH(CLU_RT_array_fill(out, std::numeric_limits<int64_t>::min(), -1, 0, 8),
                 "fill: negative_size");
}

#endif
