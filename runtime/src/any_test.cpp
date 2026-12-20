#include "any.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gc.h>
#include <gtest/gtest.h>

#include <cstdint>
#include <cstdlib>

using cluck::Actual;
using cluck::ActualKind;
using cluck::Any;
using cluck::Instance;
using cluck::TypeDescriptor;
using cluck::test::make;
using cluck::test::normal;
using cluck::test::text_of;

namespace
{
constexpr uint64_t untouched = 0xa5a5a5a5a5a5a5a5;

uint64_t word(const void *pointer)
{
    return reinterpret_cast<uintptr_t>(pointer);
}

uint64_t box(const TypeDescriptor *type, uint64_t value)
{
    return word(normal([&](clu_slot *out) { return CLU_RT_box_any(out, type, value); }).p);
}

struct Outcome
{
    uint32_t status;
    uint64_t slot;
    bool operator==(const Outcome &) const = default;
};

// The status of force, and the whole slot, which starts with every byte set.
template <typename Force> Outcome forced(Force force)
{
    clu_slot out[1];
    out[0].i = static_cast<int64_t>(untouched);
    const uint32_t status = force(out);
    return {status, static_cast<uint64_t>(out[0].i)};
}

Outcome force(const TypeDescriptor *target, uint64_t any)
{
    return forced([&](clu_slot *out) { return CLU_RT_force(out, target, any); });
}

TEST(AnyTest, ForceGivesBackAnObjectOfTheBoxedType)
{
    EXPECT_EQ(force(&CLU_RT_type_int, box(&CLU_RT_type_int, 7)), (Outcome{CLU_RT_NORMAL, 7}));
    // Only the first byte of a char's slot is written.
    EXPECT_EQ(force(&CLU_RT_type_char, box(&CLU_RT_type_char, 'x')),
              (Outcome{CLU_RT_NORMAL, (untouched & ~uint64_t{0xff}) | 'x'}));
}

TEST(AnyTest, ForceOfAnotherTypeSignalsWithoutWritingTheSlot)
{
    // Identical layouts are still different types.
    const TypeDescriptor first = {.width = 8, .possible_pointer = 1};
    const TypeDescriptor second = first;
    const uint64_t any = box(&first, 7);
    EXPECT_EQ(force(&second, any), (Outcome{CLU_RT_FIRST_SIGNAL, untouched}));
    EXPECT_EQ(force(&first, any), (Outcome{CLU_RT_NORMAL, 7}));
}

TEST(AnyTest, AnAnyIsNeverBoxedAgain)
{
    const uint64_t any = box(&CLU_RT_type_int, 7);
    EXPECT_EQ(box(&CLU_RT_type_any, any), any);
    EXPECT_EQ(force(&CLU_RT_type_any, any), (Outcome{CLU_RT_NORMAL, any}));
}

TEST(AnyTest, TheCollectorKeepsABoxedObject)
{
    const uint64_t any = box(&CLU_RT_type_string, word(make("still here")));
    EXPECT_EQ(cluck::test::gc_kind(reinterpret_cast<const void *>(any)),
              cluck::test::GcKind::Scanned);
    for (int i = 0; i < 10'000; ++i) {
        make("garbage garbage garbage");
    }
    GC_gcollect();
    const Outcome outcome = force(&CLU_RT_type_string, any);
    ASSERT_EQ(outcome.status, CLU_RT_NORMAL);
    EXPECT_EQ(text_of(reinterpret_cast<const void *>(outcome.slot)), "still here");
}

TEST(AnyTest, AForceValueReadsItsTargetFromItsInstance)
{
    const Actual target = {ActualKind::Type, word(&CLU_RT_type_int)};
    auto *instance = static_cast<Instance *>(normal([&](clu_slot *out) {
                                                 return CLU_RT_find_instance(
                                                     out, &CLU_RT_definition_force, nullptr,
                                                     &target, 1, nullptr, 0);
                                             }).p);
    using Entry = uint32_t (*)(clu_slot *, Instance *, uint64_t);
    const auto entry = reinterpret_cast<Entry>(reinterpret_cast<uintptr_t>(instance->record.entry));
    const auto call = [&](uint64_t any) {
        return forced([&](clu_slot *out) { return entry(out, instance->record.instance, any); });
    };
    EXPECT_EQ(call(box(&CLU_RT_type_int, 7)), (Outcome{CLU_RT_NORMAL, 7}));
    EXPECT_EQ(call(box(&CLU_RT_type_real, 7)), (Outcome{CLU_RT_FIRST_SIGNAL, untouched}));
}

#if GTEST_HAS_DEATH_TEST
TEST(AnyDeathTest, OnlyANewBoxNeedsMemory)
{
    EXPECT_EXIT(
        {
            const uint64_t any = box(&CLU_RT_type_int, 7);
            cluck::test::exhaust_heap();
            clu_slot out[1] = {};
            bool ok = CLU_RT_box_any(out, &CLU_RT_type_int, 8) == CLU_RT_FAILURE;
            ok = ok && text_of(out[0].p) == "out of memory";
            ok = ok && CLU_RT_box_any(out, &CLU_RT_type_any, any) == CLU_RT_NORMAL;
            ok = ok && CLU_RT_force(out, &CLU_RT_type_int, any) == CLU_RT_NORMAL;
            ok = ok && out[0].i == 7;
            std::exit(ok ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}
#endif
} // namespace
