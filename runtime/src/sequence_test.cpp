#include "array_internal.h"
#include "sequence.h"
#include "test_gc.h"
#include "test_ops.h"

#include <gtest/gtest.h>

#include <cstdint>
#include <cstring>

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
