#include "record.h"
#include "instance.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gc.h>
#include <gtest/gtest.h>

#include <cstdint>
#include <cstring>
#include <limits>

namespace
{
using AllocFn = uint32_t (*)(clu_slot *, int64_t, uint8_t);

constexpr AllocFn kAllocators[] = {
    CLU_RT_record_constructor_new,
    CLU_RT_struct_constructor_new,
};

void *alloc_normal(AllocFn fn, int64_t field_count, uint8_t pointer_free)
{
    return cluck::test::normal([&](clu_slot *out) { return fn(out, field_count, pointer_free); }).p;
}
} // namespace

TEST(RecordRuntimeTest, AllocationKindMatchesPointerFreeFlag)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;

    for (AllocFn alloc : kAllocators) {
        void *scanned = alloc_normal(alloc, 3, 0);
        ASSERT_NE(scanned, nullptr);
        EXPECT_EQ(gc_kind(scanned), GcKind::Scanned);
        EXPECT_GE(GC_size(scanned), 3 * sizeof(clu_slot));

        void *atomic = alloc_normal(alloc, 3, 1);
        ASSERT_NE(atomic, nullptr);
        EXPECT_EQ(gc_kind(atomic), GcKind::PointerFree);
        EXPECT_GE(GC_size(atomic), 3 * sizeof(clu_slot));
    }
}

TEST(RecordRuntimeTest, AllocatedSlotsStartZeroedForBothKinds)
{
    // Dirty and collect atomic blocks first so reused pointer-free memory would
    // hold non-zero bytes if allocate_fields forgot to zero it.
    constexpr size_t kDirtySlots = 8;
    for (int i = 0; i < 64; ++i) {
        void *dirty = GC_MALLOC_ATOMIC(kDirtySlots * sizeof(clu_slot));
        ASSERT_NE(dirty, nullptr);
        std::memset(dirty, 0xA5, kDirtySlots * sizeof(clu_slot));
    }
    GC_gcollect();

    for (AllocFn alloc : kAllocators) {
        for (uint8_t pointer_free : {uint8_t{0}, uint8_t{1}}) {
            auto *bytes = static_cast<const uint8_t *>(alloc_normal(alloc, kDirtySlots, pointer_free));
            ASSERT_NE(bytes, nullptr);
            for (size_t i = 0; i < kDirtySlots * sizeof(clu_slot); ++i) {
                EXPECT_EQ(bytes[i], 0u) << "non-zero byte at offset " << i;
            }
        }
    }
}

TEST(RecordRuntimeTest, ConsecutiveAllocationsHaveDistinctAddresses)
{
    for (AllocFn alloc : kAllocators) {
        void *first = alloc_normal(alloc, 2, 0);
        void *second = alloc_normal(alloc, 2, 0);
        EXPECT_NE(first, second);
    }
}

TEST(RecordRuntimeTest, OversizedFieldCountSignalsOutOfMemory)
{
    constexpr int64_t oversized =
        static_cast<int64_t>(std::numeric_limits<size_t>::max() / sizeof(clu_slot)) + 1;
    for (AllocFn alloc : kAllocators) {
        for (int64_t count : {oversized, std::numeric_limits<int64_t>::max()}) {
            for (uint8_t pointer_free : {uint8_t{0}, uint8_t{1}}) {
                clu_slot out[1] = {};
                EXPECT_EQ(alloc(out, count, pointer_free), CLU_RT_FAILURE);
                EXPECT_EQ(cluck::test::text_of(out[0].p), "out of memory");
            }
        }
    }
}

TEST(RecordRuntimeDeathTest, NonPositiveFieldCountAborts)
{
    for (AllocFn alloc : kAllocators) {
        clu_slot out[1] = {};
        EXPECT_DEATH(alloc(out, 0, 0), "invalid field_count");
        EXPECT_DEATH(alloc(out, -1, 1), "invalid field_count");
    }
}

TEST(RecordRuntimeDeathTest, InvalidPointerFreeFlagAborts)
{
    for (AllocFn alloc : kAllocators) {
        clu_slot out[1] = {};
        EXPECT_DEATH(alloc(out, 1, 2), "invalid pointer_free flag");
    }
}

namespace
{
uint32_t copy_byte(clu_slot *out, cluck::Instance *inst, uint64_t arg)
{
    EXPECT_EQ(arg, 255u);
    out->i = -1;
    out->b = inst->started;
    return CLU_NORMAL;
}

uint32_t unexpected_signal(clu_slot *, cluck::Instance *, uint64_t, uint64_t)
{
    return CLU_FIRST_SIGNAL;
}

struct SingleField
{
    cluck::Actual fields[2] = {{}, {cluck::ActualKind::Type,
                                    reinterpret_cast<uintptr_t>(&CLU_RT_type_char)}};
    cluck::Instance owner{};
    cluck::Instance callback{};
    cluck::RoutineRecord record{};
    const cluck::RoutineRecord *ops[1] = {&record};
    cluck::Instance operation{};

    explicit SingleField(const void *entry)
    {
        owner.actuals = fields;
        owner.actual_count = 2;
        callback.started = 42;
        record = {entry, &callback};
        operation.enclosing = &owner;
        operation.operations = ops;
    }
};
} // namespace

TEST(RecordRuntimeTest, CopyUsesTheCallbackInstanceAndOnlyDefinedBytes)
{
    SingleField field(reinterpret_cast<const void *>(copy_byte));
    clu_slot source = {.i = -1};
    clu_slot out;
    ASSERT_EQ(CLU_RT_fields_copy(&out, &field.operation, reinterpret_cast<uintptr_t>(&source)),
              CLU_NORMAL);
    EXPECT_EQ(static_cast<clu_slot *>(out.p)->b, 42);
    EXPECT_EQ(cluck::test::gc_kind(out.p), cluck::test::GcKind::PointerFree);

    clu_slot tagged[2] = {{.i = 0}, {.i = 255}};
    ASSERT_EQ(CLU_RT_tagged_copy(&out, &field.operation, reinterpret_cast<uintptr_t>(tagged)),
              CLU_NORMAL);
    EXPECT_EQ(static_cast<clu_slot *>(out.p)[1].i, 42);
}

TEST(RecordRuntimeDeathTest, ComponentComparisonCannotSignal)
{
    SingleField field(reinterpret_cast<const void *>(unexpected_signal));
    clu_slot source = {.b = 1};
    uintptr_t word = reinterpret_cast<uintptr_t>(&source);
    clu_slot out;
    EXPECT_DEATH(CLU_RT_fields_compare(&out, &field.operation, word, word), "invalid status 2");
}

TEST(RecordRuntimeTest, ChangingToAByteTagClearsThePreviousWord)
{
    SingleField field(nullptr);
    cluck::Actual selector{};
    field.operation.actuals = &selector;
    field.operation.actual_count = 1;
    clu_slot pair[2] = {{.i = 1}, {.i = -1}};
    ASSERT_EQ(CLU_RT_tagged_change(nullptr, &field.operation, reinterpret_cast<uintptr_t>(pair),
                                   UINT64_MAX),
              CLU_NORMAL);
    EXPECT_EQ(pair[0].i, 0);
    EXPECT_EQ(pair[1].i, 255);
}

TEST(RecordRuntimeDeathTest, InvalidTagSelectorAborts)
{
    SingleField field(nullptr);
    cluck::Actual selector{};
    selector.word = 1;
    field.operation.actuals = &selector;
    field.operation.actual_count = 1;
    clu_slot pair[2] = {};
    clu_slot out;
    EXPECT_DEATH(CLU_RT_tagged_is(&out, &field.operation, reinterpret_cast<uintptr_t>(pair)),
                 "invalid component index");
}
