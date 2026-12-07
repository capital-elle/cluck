#include "record.h"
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
