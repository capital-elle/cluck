#include "array.h"
#include "array_internal.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstring>
#include <limits>
#include <utility>

TEST(ArrayConstructTest, CopiesTheElementsAndSetsTheBounds)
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

TEST(ArrayConstructTest, StorageKindFollowsElementWidth)
{
    using cluck::test::GcKind;
    using cluck::test::gc_kind;
    uint8_t bytes[] = {1, 2, 3};
    EXPECT_EQ(gc_kind(__Array_construct(0, bytes, 3, sizeof(uint8_t)).data), GcKind::PointerFree);
    void *words[] = {bytes, nullptr};
    EXPECT_EQ(gc_kind(__Array_construct(0, words, 2, sizeof(void *)).data), GcKind::Scanned);
}

TEST(ArrayConstructDeathTest, ByteCountOverflowAborts)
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
            clu_slot out[1] = {};
            ASSERT_EQ(CLU_RT_array_low(out, array), CLU_RT_NORMAL);
            EXPECT_EQ(out[0].i, low);
            ASSERT_EQ(CLU_RT_array_high(out, array), CLU_RT_NORMAL);
            EXPECT_EQ(out[0].i, low - 1);
            ASSERT_EQ(CLU_RT_array_size(out, array), CLU_RT_NORMAL);
            EXPECT_EQ(out[0].i, 0);
            ASSERT_EQ(CLU_RT_array_empty(out, array), CLU_RT_NORMAL);
            EXPECT_EQ(out[0].b, 1);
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
    clu_slot out[1] = {};
    ASSERT_EQ(CLU_RT_array_high(out, array), CLU_RT_NORMAL);
    EXPECT_EQ(out[0].i, std::numeric_limits<int64_t>::max());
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

TEST(ArrayRuntimeTest, PredictWithASizeOfZeroReservesNothing)
{
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_predict(1, 0, 8));
    EXPECT_EQ(array->size, 0);
    EXPECT_EQ(array->capacity, 0u);
    EXPECT_EQ(array->elements, nullptr);
}

TEST(ArrayRuntimeTest, ANegativePredictionReservesRoomForTheAddls)
{
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_predict(1, -1000, 8));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 0);
    const void *elements = array->elements;
    EXPECT_NE(elements, nullptr);
    for (uint64_t i = 0; i < 1000; ++i) {
        cluck::test::array_addl(array, i);
    }
    EXPECT_EQ(array->elements, elements);

    // The magnitude of INT64_MIN isn't an int64_t.
    const auto *most = static_cast<cluck::RuntimeArray *>(
        cluck::test::array_predict(1, std::numeric_limits<int64_t>::min(), 1));
    EXPECT_GT(most->capacity, 0u);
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

TEST(ArrayRuntimeTest, AddlPastTheSmallestLowBoundSignalsFailure)
{
    const int64_t min = std::numeric_limits<int64_t>::min();
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(min, 1, 4, 8));
    const void *message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_addl(out, array, 2); });
    EXPECT_EQ(cluck::test::text_of(message), "low bound overflow");
    EXPECT_EQ(array->low, min);
    EXPECT_EQ(array->size, 1);
    EXPECT_EQ(word_at(array, 0), 4u);
}

TEST(ArrayRuntimeTest, AddlPastTheLargestSizeSignalsFailure)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    cluck::RuntimeArray array{0, max, 0, 8, nullptr};
    const void *message =
        failure_of([&](clu_slot *out) { return CLU_RT_array_addl(out, &array, 0); });
    EXPECT_EQ(cluck::test::text_of(message), "size overflow");
    EXPECT_EQ(array.low, 0);
    EXPECT_EQ(array.size, max);
}

// Removing the last element of an array whose Low is INT64_MIN would make
// High INT64_MIN - 1. Removing the only element of one whose Low is
// INT64_MAX would make Low INT64_MAX + 1.
TEST(ArrayRuntimeTest, RemovingPastTheEndsOfTheIntRangeSignalsFailure)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();

    auto *bottom = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(min, 1, 4, 8));
    EXPECT_EQ(cluck::test::text_of(
                  failure_of([&](clu_slot *out) { return CLU_RT_array_remh(out, bottom); })),
              "high bound overflow");
    EXPECT_EQ(cluck::test::text_of(failure_of(
                  [&](clu_slot *out) { return CLU_RT_array_trim(out, bottom, min, 0); })),
              "high bound overflow");
    EXPECT_EQ(bottom->low, min);
    EXPECT_EQ(bottom->size, 1);
    EXPECT_EQ(word_at(bottom, 0), 4u);
    EXPECT_EQ(cluck::test::array_reml(bottom).i, 4);
    EXPECT_EQ(bottom->low, min + 1);

    auto *top = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(max, 1, 4, 8));
    EXPECT_EQ(cluck::test::text_of(
                  failure_of([&](clu_slot *out) { return CLU_RT_array_reml(out, top); })),
              "low bound overflow");
    EXPECT_EQ(top->low, max);
    EXPECT_EQ(top->size, 1);
    EXPECT_EQ(word_at(top, 0), 4u);
    // High + 1 isn't an int, but trimming at High still works.
    cluck::test::array_trim(top, max, 1);
    EXPECT_EQ(top->low, max);
    EXPECT_EQ(top->size, 1);
    EXPECT_EQ(cluck::test::array_remh(top).i, 4);
    EXPECT_EQ(top->size, 0);
}

TEST(ArrayRuntimeTest, SetLowWithAnIllegalHighBoundSignalsFailure)
{
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 2, 0, 8));
    const void *message = failure_of([&](clu_slot *out) {
        return CLU_RT_array_set_low(out, array, std::numeric_limits<int64_t>::max());
    });
    EXPECT_EQ(cluck::test::text_of(message), "high bound overflow");
    EXPECT_EQ(array->low, 1);

    auto *empty = create(1, 1);
    EXPECT_EQ(failure_of([&](clu_slot *out) {
                  return CLU_RT_array_set_low(out, empty, std::numeric_limits<int64_t>::min());
              }),
              message);
    EXPECT_EQ(empty->low, 1);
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

TEST(ArrayRuntimeTest, AddhAppendsAndGivesNothingBack)
{
    auto *array = create(3, 8);
    clu_slot out[1];
    out[0].i = 99;
    EXPECT_EQ(CLU_RT_array_addh(out, array, 7), CLU_RT_NORMAL);
    EXPECT_EQ(out[0].i, 99);
    cluck::test::array_addh(array, 8);
    EXPECT_EQ(array->low, 3);
    EXPECT_EQ(array->size, 2);
    EXPECT_EQ(cluck::test::array_fetch(array, 3).i, 7);
    EXPECT_EQ(cluck::test::array_fetch(array, 4).i, 8);
}

TEST(ArrayRuntimeTest, AddlPrependsAndKeepsTheOtherIndexes)
{
    for (int64_t width : {1, 8}) {
        auto *array = create(1, width);
        cluck::test::array_addh(array, 10);
        cluck::test::array_addh(array, 20);
        for (uint64_t i = 0; i < 1000; ++i) {
            cluck::test::array_addl(array, i);
        }
        EXPECT_EQ(array->low, -999);
        EXPECT_EQ(array->size, 1002);
        // Index k holds -k for the addl's, then 10 and 20 for the addh's.
        for (int64_t index = -999; index <= 2; ++index) {
            const uint64_t expected = index <= 0 ? static_cast<uint64_t>(-index)
                                                  : static_cast<uint64_t>(index * 10);
            const clu_slot element = cluck::test::array_fetch(array, index);
            if (width == 1) {
                ASSERT_EQ(element.b, static_cast<uint8_t>(expected));
            } else {
                ASSERT_EQ(static_cast<uint64_t>(element.i), expected);
            }
        }
    }
}

TEST(ArrayRuntimeTest, RemhAndRemlGiveBackTheEndElements)
{
    auto *words = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(-1, 4, 0, 8));
    for (int64_t index = -1; index <= 2; ++index) {
        cluck::test::array_store(words, index, static_cast<uint64_t>(index * 10));
    }
    EXPECT_EQ(cluck::test::array_remh(words).i, 20);
    EXPECT_EQ(words->low, -1);
    EXPECT_EQ(words->size, 3);
    EXPECT_EQ(cluck::test::array_reml(words).i, -10);
    EXPECT_EQ(words->low, 0);
    EXPECT_EQ(words->size, 2);
    EXPECT_EQ(cluck::test::array_fetch(words, 0).i, 0);
    EXPECT_EQ(cluck::test::array_fetch(words, 1).i, 10);

    // A one-byte element is written as one byte, like fetch's result.
    auto *bytes = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 2, 'a', 1));
    cluck::test::array_store(bytes, 2, 'z');
    // Only the first byte of the slot may change.
    clu_slot out[1];
    const uint8_t marker[8] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
    std::memcpy(out, marker, sizeof(marker));
    EXPECT_EQ(CLU_RT_array_reml(out, bytes), CLU_RT_NORMAL);
    const uint8_t after_reml[8] = {'a', 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
    EXPECT_EQ(std::memcmp(out, after_reml, sizeof(out)), 0);
    std::memcpy(out, marker, sizeof(marker));
    EXPECT_EQ(CLU_RT_array_remh(out, bytes), CLU_RT_NORMAL);
    const uint8_t after_remh[8] = {'z', 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
    EXPECT_EQ(std::memcmp(out, after_remh, sizeof(out)), 0);
    EXPECT_EQ(bytes->low, 2);
    EXPECT_EQ(bytes->size, 0);
}

// The storage stays scanned after elements leave it, so a removed string or
// array must not stay reachable through it.
TEST(ArrayRuntimeTest, RemovedElementsDontStayInTheStorage)
{
    auto *words = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 6, 0, 8));
    for (int64_t index = 1; index <= 6; ++index) {
        cluck::test::array_store(words, index, static_cast<uint64_t>(index));
    }
    cluck::test::array_remh(words);
    EXPECT_EQ(word_at(words, 5), 0u);
    cluck::test::array_reml(words);
    EXPECT_EQ(word_at(words, 4), 0u);
    cluck::test::array_trim(words, 3, 1);
    for (size_t position = 1; position < 6; ++position) {
        EXPECT_EQ(word_at(words, position), 0u) << "position " << position;
    }
    EXPECT_EQ(word_at(words, 0), 3u);
    cluck::test::array_trim(words, 3, 0);
    EXPECT_EQ(word_at(words, 0), 0u);
}

TEST(ArrayRuntimeTest, SetLowRenumbersTheElements)
{
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 3, 0, 8));
    cluck::test::array_store(array, 1, 5);
    cluck::test::array_store(array, 3, 7);
    cluck::test::array_set_low(array, -10);
    EXPECT_EQ(array->low, -10);
    EXPECT_EQ(array->size, 3);
    EXPECT_EQ(cluck::test::array_fetch(array, -10).i, 5);
    EXPECT_EQ(cluck::test::array_fetch(array, -8).i, 7);

    const int64_t max = std::numeric_limits<int64_t>::max();
    cluck::test::array_set_low(array, max - 2);
    EXPECT_EQ(cluck::test::array_top(array).i, 7);
    auto *empty = create(1, 1);
    cluck::test::array_set_low(empty, std::numeric_limits<int64_t>::min() + 1);
    EXPECT_EQ(empty->low, std::numeric_limits<int64_t>::min() + 1);
}

TEST(ArrayRuntimeTest, TrimKeepsTheElementsFromLowForSize)
{
    auto make = [] {
        auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 5, 0, 8));
        for (int64_t index = 1; index <= 5; ++index) {
            cluck::test::array_store(array, index, static_cast<uint64_t>(index));
        }
        return array;
    };

    auto *middle = make();
    cluck::test::array_trim(middle, 2, 2);
    EXPECT_EQ(middle->low, 2);
    EXPECT_EQ(middle->size, 2);
    EXPECT_EQ(cluck::test::array_fetch(middle, 2).i, 2);
    EXPECT_EQ(cluck::test::array_fetch(middle, 3).i, 3);

    // A size past High keeps everything up to High.
    auto *tail = make();
    cluck::test::array_trim(tail, 4, std::numeric_limits<int64_t>::max());
    EXPECT_EQ(tail->low, 4);
    EXPECT_EQ(tail->size, 2);
    EXPECT_EQ(cluck::test::array_top(tail).i, 5);

    auto *emptied = make();
    cluck::test::array_trim(emptied, 1, 0);
    EXPECT_EQ(emptied->low, 1);
    EXPECT_EQ(emptied->size, 0);

    // Low may be one past High, which leaves the array empty.
    auto *past = make();
    cluck::test::array_trim(past, 6, 3);
    EXPECT_EQ(past->low, 6);
    EXPECT_EQ(past->size, 0);

    // An empty array has no storage, and Low is its only legal trim point.
    auto *empty = create(5, 8);
    cluck::test::array_trim(empty, 5, 10);
    EXPECT_EQ(empty->low, 5);
    EXPECT_EQ(empty->size, 0);

    auto *bytes = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(0, 3, 'a', 1));
    cluck::test::array_store(bytes, 1, 'b');
    cluck::test::array_trim(bytes, 1, 1);
    EXPECT_EQ(bytes->size, 1);
    EXPECT_EQ(cluck::test::array_bottom(bytes).b, 'b');
}

TEST(ArrayRuntimeTest, AccessOutsideTheBoundsSignalsBounds)
{
    clu_slot out[1] = {};
    auto *array = create(-1, 8);
    cluck::test::array_constructor_addh(array, 10);
    cluck::test::array_constructor_addh(array, 20);
    for (int64_t index : {int64_t{-2}, int64_t{1}}) {
        EXPECT_EQ(CLU_RT_array_fetch(out, array, index), 2u);
        EXPECT_EQ(CLU_RT_array_store(out, array, index, 99), 2u);
    }
    EXPECT_EQ(array->low, -1);
    EXPECT_EQ(array->size, 2);
    EXPECT_EQ(word_at(array, 0), 10u);
    EXPECT_EQ(word_at(array, 1), 20u);

    auto *empty = create(1, 1);
    EXPECT_EQ(CLU_RT_array_bottom(out, empty), 2u);
    EXPECT_EQ(CLU_RT_array_top(out, empty), 2u);
}

// Subtracting Low from an index, or adding Size to Low, would overflow here.
TEST(ArrayRuntimeTest, BoundsChecksDontOverflowAtTheEndsOfTheIntRange)
{
    clu_slot out[1] = {};
    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    auto *bottom = cluck::test::array_fill(min, 1, 0, 8);
    EXPECT_EQ(CLU_RT_array_fetch(out, bottom, max), 2u);
    auto *top = cluck::test::array_fill(max, 1, 0, 8);
    EXPECT_EQ(CLU_RT_array_fetch(out, top, min), 2u);
}

TEST(ArrayRuntimeTest, FillWithANegativeSizeSignalsNegativeSize)
{
    clu_slot out[1] = {};
    for (int64_t size : {int64_t{-1}, std::numeric_limits<int64_t>::min()}) {
        EXPECT_EQ(CLU_RT_array_fill(out, 1, size, 0, 8), 2u);
    }
    // No array has low bound INT64_MIN and size -1, but negative_size wins.
    EXPECT_EQ(CLU_RT_array_fill(out, std::numeric_limits<int64_t>::min(), -1, 0, 8), 2u);
}

TEST(ArrayRuntimeTest, RemovingFromAnEmptyArraySignalsBoundsAndLeavesItUnchanged)
{
    clu_slot out[1] = {};
    auto *empty = create(3, 8);
    EXPECT_EQ(CLU_RT_array_remh(out, empty), 2u);
    EXPECT_EQ(CLU_RT_array_reml(out, empty), 2u);
    EXPECT_EQ(empty->low, 3);
    EXPECT_EQ(empty->size, 0);
    EXPECT_EQ(empty->capacity, 0u);
    EXPECT_EQ(empty->elements, nullptr);
}

TEST(ArrayRuntimeTest, TrimOutsideTheBoundsOrWithANegativeSizeSignalsAndLeavesItUnchanged)
{
    clu_slot out[1] = {};
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(1, 3, 0, 8));
    for (int64_t index : {1, 2, 3}) {
        cluck::test::array_store(array, index, static_cast<uint64_t>(index * 10));
    }
    EXPECT_EQ(CLU_RT_array_trim(out, array, 0, 1), 2u);
    EXPECT_EQ(CLU_RT_array_trim(out, array, 5, 0), 2u);
    EXPECT_EQ(CLU_RT_array_trim(out, array, 1, -1), 3u);
    // Appendix II checks bounds before negative_size.
    EXPECT_EQ(CLU_RT_array_trim(out, array, 5, -1), 2u);
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 3);
    EXPECT_EQ(word_at(array, 0), 10u);
    EXPECT_EQ(word_at(array, 1), 20u);
    EXPECT_EQ(word_at(array, 2), 30u);

    auto *empty = static_cast<cluck::RuntimeArray *>(cluck::test::array_create(5, 8));
    EXPECT_EQ(CLU_RT_array_trim(out, empty, 6, 0), 2u);
    EXPECT_EQ(empty->low, 5);
    EXPECT_EQ(empty->size, 0);

    const int64_t max = std::numeric_limits<int64_t>::max();
    const int64_t min = std::numeric_limits<int64_t>::min();
    auto *bottom = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(min, 1, 7, 8));
    EXPECT_EQ(CLU_RT_array_trim(out, bottom, max, 0), 2u);
    EXPECT_EQ(bottom->low, min);
    EXPECT_EQ(bottom->size, 1);
    EXPECT_EQ(word_at(bottom, 0), 7u);
    auto *top = static_cast<cluck::RuntimeArray *>(cluck::test::array_fill(max, 1, 9, 8));
    EXPECT_EQ(CLU_RT_array_trim(out, top, min, 0), 2u);
    EXPECT_EQ(top->low, max);
    EXPECT_EQ(top->size, 1);
    EXPECT_EQ(word_at(top, 0), 9u);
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
#endif
