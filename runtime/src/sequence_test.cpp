#include "array_internal.h"
#include "sequence.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstdint>
#include <cstring>
#include <limits>
#include <vector>

namespace
{
cluck::RuntimeArray *sequence_new(int64_t elem_size)
{
    return static_cast<cluck::RuntimeArray *>(
        cluck::test::normal([&](clu_slot *out) { return CLU_RT_sequence_new(out, elem_size); }).p);
}

void *constructor_addh(void *sequence, uint64_t element)
{
    return cluck::test::normal([&](clu_slot *out) {
               return CLU_RT_sequence_constructor_addh(out, sequence, element);
           })
        .p;
}

cluck::RuntimeArray *result(clu_slot slot)
{
    return static_cast<cluck::RuntimeArray *>(slot.p);
}

cluck::RuntimeArray *words(std::initializer_list<uint64_t> values)
{
    cluck::RuntimeArray *sequence = sequence_new(8);
    for (uint64_t value : values) {
        constructor_addh(sequence, value);
    }
    return sequence;
}

std::vector<uint64_t> words_of(const cluck::RuntimeArray *sequence)
{
    EXPECT_EQ(sequence->low, 1);
    EXPECT_EQ(sequence->elem_size, 8);
    std::vector<uint64_t> values(static_cast<size_t>(sequence->size));
    if (!values.empty()) {
        std::memcpy(values.data(), sequence->elements, values.size() * sizeof(uint64_t));
    }
    return values;
}

std::vector<uint8_t> bytes_of(const cluck::RuntimeArray *sequence)
{
    EXPECT_EQ(sequence->low, 1);
    EXPECT_EQ(sequence->elem_size, 1);
    const auto *bytes = static_cast<const uint8_t *>(sequence->elements);
    return {bytes, bytes + sequence->size};
}

template <typename Call> const void *failure_of(Call call)
{
    clu_slot out[1] = {};
    EXPECT_EQ(call(out), CLU_RT_FAILURE);
    return out[0].p;
}
} // namespace

TEST(SequenceRuntimeTest, NewIsEmptyWithLowBoundOne)
{
    for (int64_t width : {1, 8}) {
        cluck::RuntimeArray *sequence = sequence_new(width);
        EXPECT_EQ(sequence->low, 1);
        EXPECT_EQ(sequence->size, 0);
        EXPECT_EQ(sequence->elem_size, width);
        EXPECT_EQ(cluck::test::gc_kind(sequence), cluck::test::GcKind::Scanned);
    }
}

TEST(SequenceRuntimeTest, ConstructorAddhAppendsInOrderAndGivesBackTheSequence)
{
    cluck::RuntimeArray *words = sequence_new(8);
    const uint64_t values[] = {0xFFFFFFFFFFFFFFFF, 7, 0x8000000000000000};
    for (uint64_t value : values) {
        EXPECT_EQ(constructor_addh(words, value), words);
    }
    ASSERT_EQ(words->size, 3);
    EXPECT_EQ(words->low, 1);
    EXPECT_EQ(std::memcmp(words->elements, values, sizeof(values)), 0);
    EXPECT_EQ(cluck::test::gc_kind(words->elements), cluck::test::GcKind::Scanned);

    cluck::RuntimeArray *bytes = sequence_new(1);
    EXPECT_EQ(constructor_addh(bytes, 'a'), bytes);
    EXPECT_EQ(constructor_addh(bytes, 0x1FF), bytes);
    ASSERT_EQ(bytes->size, 2);
    const auto *stored = static_cast<const uint8_t *>(bytes->elements);
    EXPECT_EQ(stored[0], 'a');
    EXPECT_EQ(stored[1], 0xFF);
    EXPECT_EQ(cluck::test::gc_kind(bytes->elements), cluck::test::GcKind::PointerFree);
}

TEST(SequenceRuntimeTest, FillAndE2sMakeSequencesWithLowBoundOne)
{
    using cluck::test::normal;
    auto *filled =
        result(normal([](clu_slot *out) { return CLU_RT_sequence_fill(out, 3, 0x1FF, 1); }));
    EXPECT_EQ(bytes_of(filled), (std::vector<uint8_t>{0xFF, 0xFF, 0xFF}));
    EXPECT_EQ(cluck::test::gc_kind(filled->elements), cluck::test::GcKind::PointerFree);

    auto *single = result(normal([](clu_slot *out) { return CLU_RT_sequence_e2s(out, 42, 8); }));
    EXPECT_EQ(words_of(single), (std::vector<uint64_t>{42}));
    EXPECT_EQ(cluck::test::gc_kind(single->elements), cluck::test::GcKind::Scanned);
}

TEST(SequenceRuntimeTest, SizeAndEmpty)
{
    using cluck::test::normal;
    for (auto *sequence : {words({}), words({5, 6})}) {
        EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_sequence_size(out, sequence); }).i,
                  sequence->size);
        EXPECT_EQ(cluck::test::normal_bool(
                      [&](clu_slot *out) { return CLU_RT_sequence_empty(out, sequence); }),
                  sequence->size == 0);
    }
}

TEST(SequenceRuntimeTest, FetchBottomAndTopReadElementsInTheirOwnWidth)
{
    using cluck::test::normal;
    cluck::RuntimeArray *sequence = words({4, 5, 6});
    EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_sequence_fetch(out, sequence, 2); }).i, 5);
    EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_sequence_bottom(out, sequence); }).i, 4);
    EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_sequence_top(out, sequence); }).i, 6);

    cluck::RuntimeArray *letters = sequence_new(1);
    constructor_addh(letters, 'x');
    EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_sequence_fetch(out, letters, 1); }).b, 'x');
}

// Every operation that makes a sequence from another leaves the original as
// it was.
TEST(SequenceRuntimeTest, DerivedSequencesAreNewAndLeaveTheOriginalUnchanged)
{
    using cluck::test::normal;
    cluck::RuntimeArray *original = words({1, 2, 3});
    const auto derive = [&](auto call) {
        cluck::RuntimeArray *derived = result(normal(call));
        EXPECT_NE(derived, original);
        EXPECT_EQ(words_of(original), (std::vector<uint64_t>{1, 2, 3}));
        return words_of(derived);
    };
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_replace(out, original, 2, 9); }),
              (std::vector<uint64_t>{1, 9, 3}));
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_addh(out, original, 4); }),
              (std::vector<uint64_t>{1, 2, 3, 4}));
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_addl(out, original, 0); }),
              (std::vector<uint64_t>{0, 1, 2, 3}));
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_remh(out, original); }),
              (std::vector<uint64_t>{1, 2}));
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_reml(out, original); }),
              (std::vector<uint64_t>{2, 3}));
    EXPECT_EQ(derive([&](clu_slot *out) { return CLU_RT_sequence_subseq(out, original, 2, 1); }),
              (std::vector<uint64_t>{2}));
    EXPECT_EQ(
        derive([&](clu_slot *out) { return CLU_RT_sequence_concat(out, original, original); }),
        (std::vector<uint64_t>{1, 2, 3, 1, 2, 3}));
}

TEST(SequenceRuntimeTest, OneByteElementsStayOneByte)
{
    using cluck::test::normal;
    cluck::RuntimeArray *letters = sequence_new(1);
    constructor_addh(letters, 'b');
    auto *added =
        result(normal([&](clu_slot *out) { return CLU_RT_sequence_addl(out, letters, 'a'); }));
    auto *joined =
        result(normal([&](clu_slot *out) { return CLU_RT_sequence_concat(out, added, letters); }));
    auto *replaced =
        result(normal([&](clu_slot *out) { return CLU_RT_sequence_replace(out, joined, 3, 'c'); }));
    EXPECT_EQ(bytes_of(replaced), (std::vector<uint8_t>{'a', 'b', 'c'}));
    EXPECT_EQ(cluck::test::gc_kind(replaced->elements), cluck::test::GcKind::PointerFree);
}

TEST(SequenceRuntimeTest, SubseqTakesAtMostWhatIsThere)
{
    using cluck::test::normal;
    cluck::RuntimeArray *sequence = words({1, 2, 3});
    const auto subseq = [&](int64_t index, int64_t count) {
        return words_of(result(normal(
            [&](clu_slot *out) { return CLU_RT_sequence_subseq(out, sequence, index, count); })));
    };
    EXPECT_EQ(subseq(2, 10), (std::vector<uint64_t>{2, 3}));
    EXPECT_EQ(subseq(1, 0), std::vector<uint64_t>{});
    EXPECT_EQ(subseq(4, 1), std::vector<uint64_t>{});
}

TEST(SequenceRuntimeTest, ArrayConversionsCopyWithLowBoundOne)
{
    using cluck::test::normal;
    auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::array_create(-5, 8));
    cluck::test::array_addh(array, 7);
    cluck::test::array_addh(array, 8);

    auto *sequence = result(normal([&](clu_slot *out) { return CLU_RT_sequence_a2s(out, array); }));
    cluck::test::array_store(array, -5, 0);
    EXPECT_EQ(words_of(sequence), (std::vector<uint64_t>{7, 8}));

    auto *back = result(normal([&](clu_slot *out) { return CLU_RT_sequence_s2a(out, sequence); }));
    EXPECT_NE(back, sequence);
    cluck::test::array_addh(back, 9);
    EXPECT_EQ(words_of(back), (std::vector<uint64_t>{7, 8, 9}));
    EXPECT_EQ(words_of(sequence), (std::vector<uint64_t>{7, 8}));
}

// Synthetic private headers exercise otherwise unreachable sizes.
TEST(SequenceRuntimeTest, GrowingPastTheLargestSizeSignalsFailure)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    cluck::RuntimeArray largest{1, max, 0, 8, nullptr};
    cluck::RuntimeArray *one = words({1});
    for (const void *message :
         {failure_of([&](clu_slot *out) { return CLU_RT_sequence_addh(out, &largest, 0); }),
          failure_of([&](clu_slot *out) { return CLU_RT_sequence_addl(out, &largest, 0); }),
          failure_of([&](clu_slot *out) { return CLU_RT_sequence_concat(out, &largest, one); })}) {
        EXPECT_EQ(cluck::test::text_of(message), "size overflow");
    }
}

TEST(SequenceRuntimeTest, InvalidArgsSignalDeclaredExceptions)
{
    cluck::RuntimeArray *sequence = words({1, 2});
    cluck::RuntimeArray *empty = sequence_new(8);
    clu_slot out[1] = {};
    for (int64_t index : {int64_t{0}, int64_t{3}, std::numeric_limits<int64_t>::min(),
                          std::numeric_limits<int64_t>::max()}) {
        EXPECT_EQ(CLU_RT_sequence_fetch(out, sequence, index), 2u);
        EXPECT_EQ(CLU_RT_sequence_replace(out, sequence, index, 0), 2u);
    }
    for (int64_t index : {int64_t{0}, int64_t{4}, std::numeric_limits<int64_t>::min(),
                          std::numeric_limits<int64_t>::max()}) {
        EXPECT_EQ(CLU_RT_sequence_subseq(out, sequence, index, 1), 2u);
    }
    EXPECT_EQ(CLU_RT_sequence_subseq(out, sequence, 1, -1), 3u);
    EXPECT_EQ(CLU_RT_sequence_subseq(out, sequence, 1, std::numeric_limits<int64_t>::min()), 3u);
    // Bounds is checked before negative_size.
    EXPECT_EQ(CLU_RT_sequence_subseq(out, sequence, 0, -1), 2u);
    EXPECT_EQ(CLU_RT_sequence_subseq(out, sequence, 4, -1), 2u);

    EXPECT_EQ(CLU_RT_sequence_fill(out, -1, 0, 8), 2u);
    EXPECT_EQ(CLU_RT_sequence_fill(out, std::numeric_limits<int64_t>::min(), 0, 8), 2u);
    EXPECT_EQ(CLU_RT_sequence_bottom(out, empty), 2u);
    EXPECT_EQ(CLU_RT_sequence_top(out, empty), 2u);
    EXPECT_EQ(CLU_RT_sequence_remh(out, empty), 2u);
    EXPECT_EQ(CLU_RT_sequence_reml(out, empty), 2u);
    EXPECT_EQ(words_of(sequence), (std::vector<uint64_t>{1, 2}));
    EXPECT_EQ(words_of(empty), std::vector<uint64_t>{});
}

namespace
{
uint32_t copy_and_mutate(clu_slot *out, cluck::Instance *inst, uint64_t value)
{
    auto *source = static_cast<cluck::RuntimeArray *>(inst->block);
    cluck::write_element(source, 1, 99);
    out->b = static_cast<uint8_t>(value + 1);
    return CLU_NORMAL;
}
} // namespace

TEST(SequenceRuntimeTest, CollectionCopyReadsFromAPrivateSnapshot)
{
    auto *source = sequence_new(1);
    constructor_addh(source, 3);
    constructor_addh(source, 7);
    cluck::Instance callback{};
    callback.block = source;
    cluck::RoutineRecord record{reinterpret_cast<const void *>(copy_and_mutate), &callback};
    const cluck::RoutineRecord *ops[] = {&record};
    cluck::Actual type{cluck::ActualKind::Type, reinterpret_cast<uintptr_t>(&CLU_RT_type_char)};
    cluck::Instance inst{};
    inst.actuals = &type;
    inst.operations = ops;
    clu_slot out;
    ASSERT_EQ(CLU_RT_collection_copy(&out, &inst, reinterpret_cast<uintptr_t>(source)), CLU_NORMAL);
    auto *copy = result(out);
    EXPECT_EQ(cluck::test::gc_kind(copy->elements), cluck::test::GcKind::PointerFree);
    EXPECT_EQ(static_cast<uint8_t *>(copy->elements)[1], 8);
    EXPECT_EQ(static_cast<uint8_t *>(source->elements)[1], 99);
}

namespace
{
uint32_t counted_copy(clu_slot *out, cluck::Instance *inst, uint64_t value)
{
    auto &calls = *static_cast<unsigned *>(inst->block);
    out->b = static_cast<uint8_t>(value + ++calls);
    return CLU_NORMAL;
}
} // namespace

TEST(SequenceRuntimeTest, ArrayFillCopyPassesTheOriginalToEachCall)
{
    unsigned calls = 0;
    cluck::Instance callback{};
    callback.block = &calls;
    cluck::RoutineRecord record{reinterpret_cast<const void *>(counted_copy), &callback};
    const cluck::RoutineRecord *ops[] = {&record};
    cluck::Actual type{cluck::ActualKind::Type, reinterpret_cast<uintptr_t>(&CLU_RT_type_char)};
    cluck::Instance inst{};
    inst.actuals = &type;
    inst.operations = ops;
    clu_slot out;
    ASSERT_EQ(CLU_RT_array_fill_copy(&out, &inst, 1, 3, 'a'), CLU_NORMAL);
    EXPECT_EQ(calls, 3u);
    EXPECT_EQ(bytes_of(result(out)), (std::vector<uint8_t>{'b', 'c', 'd'}));
    EXPECT_EQ(cluck::test::gc_kind(result(out)->elements), cluck::test::GcKind::PointerFree);

    calls = 0;
    const auto low = std::numeric_limits<int64_t>::max();
    EXPECT_EQ(CLU_RT_array_fill_copy(&out, &inst, low, 3, 'a'), CLU_FAILURE);
    EXPECT_EQ(calls, 2u);
}
