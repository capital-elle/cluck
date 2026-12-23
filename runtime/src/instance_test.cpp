#include "instance.h"
#include "test_gc.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <bit>
#include <cstdlib>
#include <cstring>
#include <initializer_list>
#include <set>
#include <string>
#include <vector>

using cluck::Actual;
using cluck::ActualKind;
using cluck::Definition;
using cluck::Instance;
using cluck::RoutineRecord;
using cluck::TypeDescriptor;
using cluck::test::make;
using cluck::test::text_of;

namespace
{
// Each test uses its own definitions, because instances last as long as the
// test binary does.
void entry_a()
{
}

void entry_b()
{
}

const void *entry(void (*function)())
{
    return reinterpret_cast<const void *>(function);
}

Definition routine(void (*function)(), uint64_t private_size = 0)
{
    return {.entry = entry(function), .private_size = private_size};
}

Definition type_generator(uint64_t private_size = 0)
{
    return {.entry = nullptr, .private_size = private_size};
}

Actual type(const TypeDescriptor *descriptor)
{
    return {ActualKind::Type, reinterpret_cast<uintptr_t>(descriptor)};
}

Actual integer(int64_t value)
{
    return {ActualKind::Int, static_cast<uint64_t>(value)};
}

Actual real(double value)
{
    return {ActualKind::Real, std::bit_cast<uint64_t>(value)};
}

Actual character(uint8_t value)
{
    return {ActualKind::Char, value};
}

Actual string(const std::string &text)
{
    return {ActualKind::String, reinterpret_cast<uintptr_t>(make(text))};
}

Instance *find(const Definition &definition, std::initializer_list<Actual> actuals,
               Instance *enclosing = nullptr,
               std::initializer_list<const RoutineRecord *> operations = {})
{
    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_find_instance(out, &definition, enclosing, actuals.begin(), actuals.size(),
                                   operations.begin(), operations.size()),
              CLU_RT_NORMAL);
    return static_cast<Instance *>(out[0].p);
}

void *block(Instance *instance)
{
    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_instance_block(out, instance), CLU_RT_NORMAL);
    return out[0].p;
}
} // namespace

TEST(TypeDescriptorTest, BuiltInTypesHaveTheirSlotWidthAndScanning)
{
    struct Expected
    {
        const TypeDescriptor *type;
        uint8_t width;
        uint8_t possible_pointer;
    };
    const Expected expected[] = {
        {&CLU_RT_type_null, 1, 0},   {&CLU_RT_type_bool, 1, 0},   {&CLU_RT_type_char, 1, 0},
        {&CLU_RT_type_int, 8, 0},    {&CLU_RT_type_real, 8, 0},   {&CLU_RT_type_string, 8, 1},
        {&CLU_RT_type_date, 8, 1},
        {&CLU_RT_type_file_name, 8, 1},
        {&CLU_RT_type_stream, 8, 1},
        {&CLU_RT_type_any, 8, 1},
    };
    std::set<const TypeDescriptor *> addresses;
    for (const Expected &e : expected) {
        EXPECT_EQ(e.type->width, e.width);
        EXPECT_EQ(e.type->possible_pointer, e.possible_pointer);
        addresses.insert(e.type);
    }
    EXPECT_EQ(addresses.size(), std::size(expected));
}

TEST(InstanceTest, ConstructedTypesAreInternedByTheirComponents)
{
    Instance *ints = find(CLU_RT_definition_array, {type(&CLU_RT_type_int)});
    Instance *chars = find(CLU_RT_definition_array, {type(&CLU_RT_type_char)});
    Instance *nested = find(CLU_RT_definition_array, {type(&ints->type)});
    Instance *sequence = find(CLU_RT_definition_sequence, {type(&CLU_RT_type_int)});

    EXPECT_EQ(find(CLU_RT_definition_array, {type(&CLU_RT_type_int)}), ints);
    EXPECT_EQ(find(CLU_RT_definition_array, {type(&ints->type)}), nested);
    EXPECT_EQ(std::set<Instance *>({ints, chars, nested, sequence}).size(), 4u);

    EXPECT_EQ(nested->definition, &CLU_RT_definition_array);
    EXPECT_EQ(nested->enclosing, nullptr);
    EXPECT_EQ(nested->actuals[0].kind, ActualKind::Type);
    EXPECT_EQ(nested->actuals[0].word, reinterpret_cast<uintptr_t>(&ints->type));
    for (Instance *instance : {ints, chars, nested, sequence}) {
        EXPECT_EQ(instance->type.width, 8);
        EXPECT_EQ(instance->type.possible_pointer, 1);
        EXPECT_EQ(cluck::test::gc_kind(instance), cluck::test::GcKind::Scanned);
    }
}

TEST(InstanceTest, ActualsMatchByKindOrderAndValue)
{
    static const Definition p = routine(entry_a);
    Instance *one_two = find(p, {integer(1), integer(2)});

    EXPECT_EQ(find(p, {integer(1), integer(2)}), one_two);
    EXPECT_NE(find(p, {integer(2), integer(1)}), one_two);
    EXPECT_NE(find(p, {integer(1)}), one_two);
    EXPECT_NE(find(p, {character(1), integer(2)}), one_two);
}

TEST(InstanceTest, StringsMatchByTheirBytes)
{
    static const Definition p = routine(entry_a);
    Instance *ab = find(p, {string("ab")});
    Instance *nul_b = find(p, {string(std::string("a\0b", 3))});

    EXPECT_EQ(find(p, {string("ab")}), ab);
    EXPECT_NE(find(p, {string("a")}), ab);
    EXPECT_EQ(find(p, {string(std::string("a\0b", 3))}), nul_b);
    EXPECT_NE(find(p, {string(std::string("a\0c", 3))}), nul_b);
}

TEST(InstanceTest, ZeroAndNegativeZeroSelectOneInstance)
{
    static const Definition p = routine(entry_a);
    static const Definition q = routine(entry_b);
    Instance *negative_first = find(p, {real(-0.0)});
    Instance *positive_first = find(q, {real(0.0)});

    EXPECT_EQ(find(p, {real(0.0)}), negative_first);
    EXPECT_EQ(find(q, {real(-0.0)}), positive_first);
    EXPECT_NE(find(p, {real(1.0)}), negative_first);
    EXPECT_EQ(negative_first->actuals[0].word, 0u);
}

TEST(InstanceTest, OperationsOfAClusterAreKeyedByItsInstance)
{
    static const Definition cluster = type_generator();
    static const Definition operation = routine(entry_a);
    Instance *of_int = find(cluster, {type(&CLU_RT_type_int)});
    Instance *of_char = find(cluster, {type(&CLU_RT_type_char)});
    Instance *op = find(operation, {integer(1)}, of_int);

    EXPECT_EQ(find(operation, {integer(1)}, of_int), op);
    EXPECT_NE(find(operation, {integer(1)}, of_char), op);
    EXPECT_NE(find(operation, {integer(1)}), op);
    EXPECT_EQ(op->enclosing, of_int);
}

TEST(InstanceTest, ARoutineInstanceHoldsItsCanonicalRecord)
{
    static const Definition a = routine(entry_a);
    static const Definition b = routine(entry_b);
    Instance *a_int = find(a, {type(&CLU_RT_type_int)});
    Instance *b_int = find(b, {type(&CLU_RT_type_int)});

    EXPECT_EQ(a_int->record.entry, entry(entry_a));
    EXPECT_EQ(a_int->record.instance, a_int);
    EXPECT_EQ(&find(a, {type(&CLU_RT_type_int)})->record, &a_int->record);
    EXPECT_EQ(b_int->record.entry, entry(entry_b));
}

TEST(InstanceTest, TheFirstLookupSuppliesTheOperations)
{
    static const Definition p = routine(entry_a);
    static const Definition lt = routine(entry_b);
    const RoutineRecord *first = &find(lt, {integer(1)})->record;
    const RoutineRecord *second = &find(lt, {integer(2)})->record;
    Instance *instance = find(p, {type(&CLU_RT_type_int)}, nullptr, {first, second});

    EXPECT_EQ(find(p, {type(&CLU_RT_type_int)}, nullptr, {second, first}), instance);
    EXPECT_EQ(instance->operations[0], first);
    EXPECT_EQ(instance->operations[1], second);
}

TEST(InstanceTest, EveryInstanceSurvivesGrowthAndCollection)
{
    // Far more instances than the table starts with, each holding the only
    // pointer to its string. Keep their addresses where the collector can't
    // see them.
    static const Definition p = routine(entry_a);
    std::vector<uintptr_t> addresses;
    for (int i = 0; i < 1000; ++i) {
        addresses.push_back(reinterpret_cast<uintptr_t>(find(p, {string(std::to_string(i))})));
    }
    GC_gcollect();
    for (int i = 0; i < 1000; ++i) {
        Instance *instance = find(p, {string(std::to_string(i))});
        ASSERT_EQ(reinterpret_cast<uintptr_t>(instance), addresses[i]);
        EXPECT_EQ(text_of(reinterpret_cast<const void *>(instance->actuals[0].word)),
                  std::to_string(i));
    }
}

TEST(InstanceTest, ClusterAndOperationInstancesHaveSeparateStorage)
{
    static const Definition cluster = type_generator(24);
    static const Definition operation = routine(entry_a, 16);
    Instance *c = find(cluster, {type(&CLU_RT_type_int)});
    Instance *q1 = find(operation, {integer(1)}, c);
    Instance *q2 = find(operation, {integer(2)}, c);
    for (const Instance *instance : {c, q1, q2}) {
        EXPECT_EQ(instance->block, nullptr);
        EXPECT_EQ(instance->started, 0);
    }

    void *q1_block = block(q1);
    EXPECT_EQ(c->block, nullptr);
    EXPECT_EQ(block(q1), q1_block);
    EXPECT_EQ(std::set<void *>({q1_block, block(q2), block(c)}).size(), 3u);
    EXPECT_EQ(cluck::test::gc_kind(q1_block), cluck::test::GcKind::Scanned);
    EXPECT_GE(GC_size(q1_block), 16u);
    EXPECT_GE(GC_size(c->block), 24u);
    const uint8_t zeros[24] = {};
    EXPECT_EQ(std::memcmp(q1_block, zeros, 16), 0);
    EXPECT_EQ(std::memcmp(c->block, zeros, 24), 0);

    q1->started = 1;
    EXPECT_EQ(find(operation, {integer(1)}, c)->started, 1);
    EXPECT_EQ(q2->started, 0);
    EXPECT_EQ(c->started, 0);
}

#if GTEST_HAS_DEATH_TEST
TEST(InstanceDeathTest, AFailedLookupCanBeRetried)
{
    EXPECT_EXIT(
        {
            static const Definition p = routine(entry_a);
            const Actual one = integer(1);
            const Actual two = integer(2);
            clu_slot out[1] = {};
            bool ok = CLU_RT_find_instance(out, &p, nullptr, &one, 1, nullptr, 0) == CLU_RT_NORMAL;
            const void *existing = out[0].p;

            cluck::test::exhaust_heap();
            ok = ok && CLU_RT_find_instance(out, &p, nullptr, &one, 1, nullptr, 0) ==
                           CLU_RT_NORMAL;
            ok = ok && out[0].p == existing;
            ok = ok && CLU_RT_find_instance(out, &p, nullptr, &two, 1, nullptr, 0) ==
                           CLU_RT_FAILURE;
            ok = ok && text_of(out[0].p) == "out of memory";

            cluck::test::restore_heap();
            ok = ok && CLU_RT_find_instance(out, &p, nullptr, &two, 1, nullptr, 0) ==
                           CLU_RT_NORMAL;
            const void *created = out[0].p;
            ok = ok && CLU_RT_find_instance(out, &p, nullptr, &two, 1, nullptr, 0) ==
                           CLU_RT_NORMAL;
            ok = ok && out[0].p == created && created != existing;
            std::exit(ok ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}

TEST(InstanceDeathTest, AFailedBlockAllocationCanBeRetried)
{
    // Like f[t] in the design, which needs a block only for its caches.
    EXPECT_EXIT(
        {
            static const Definition f = routine(entry_a, 16);
            Instance *instance = find(f, {type(&CLU_RT_type_int)});
            clu_slot out[1] = {};

            cluck::test::exhaust_heap();
            bool ok = CLU_RT_instance_block(out, instance) == CLU_RT_FAILURE;
            ok = ok && text_of(out[0].p) == "out of memory" && instance->block == nullptr;
            ok = ok && instance->started == 0;

            cluck::test::restore_heap();
            ok = ok && CLU_RT_instance_block(out, instance) == CLU_RT_NORMAL;
            ok = ok && out[0].p != nullptr && out[0].p == instance->block;
            ok = ok && instance->started == 0;
            std::exit(ok ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}

TEST(InstanceDeathTest, AnInstanceWithoutABlockCantAllocateOne)
{
    static const Definition p = routine(entry_a);
    Instance *instance = find(p, {integer(1)});
    clu_slot out[1];
    EXPECT_DEATH(CLU_RT_instance_block(out, instance),
                 "cluck: internal error: instance has no private block");
}

TEST(InstanceDeathTest, AnActualThatIsntCanonicalAborts)
{
    static const Definition p = routine(entry_a);
    for (const Actual actual : {Actual{ActualKind::Char, 0x100}, Actual{ActualKind{7}, 0}}) {
        EXPECT_DEATH(
            {
                clu_slot out[1];
                CLU_RT_find_instance(out, &p, nullptr, &actual, 1, nullptr, 0);
            },
            "cluck: internal error: invalid actual parameter");
    }
}
#endif
