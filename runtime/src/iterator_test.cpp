#include "iterator.h"
#include "array.h"
#include "sequence.h"
#include "test_strings.h"

#include <gtest/gtest.h>
#include <vector>

namespace
{
struct Items
{
    std::vector<int64_t> values;
    size_t limit = 5;
    void *array = nullptr;
};

uint32_t collect(void *env, const clu_slot *item)
{
    auto &items = *static_cast<Items *>(env);
    items.values.push_back(item->i);
    return items.values.size() >= items.limit ? CLU_RT_STOP : CLU_RT_NEXT;
}

uint32_t collect_byte(void *env, const clu_slot *item)
{
    const clu_slot widened{.i = item->b};
    return collect(env, &widened);
}

TEST(Iterator, RangesStopBeforeOverflow)
{
    Items items;
    clu_slot out{.i = 42};
    EXPECT_EQ(CLU_RT_int_from_to(&out, collect, &items, INT64_MAX - 1, INT64_MAX), CLU_RT_NORMAL);
    EXPECT_EQ(CLU_RT_int_from_to_by(&out, collect, &items, 0, INT64_MIN, INT64_MIN), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{INT64_MAX - 1, INT64_MAX, 0, INT64_MIN}));
    items.values.clear();
    EXPECT_EQ(CLU_RT_int_from_to_by(&out, collect, &items, INT64_MAX - 1, INT64_MAX, 2),
              CLU_RT_NORMAL);
    EXPECT_EQ(CLU_RT_int_from_to_by(&out, collect, &items, 1, 2, -1), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{INT64_MAX - 1}));
    EXPECT_EQ(out.i, 42);
}

TEST(Iterator, ZeroStepRepeatsUntilStop)
{
    Items items;
    items.limit = 2;
    clu_slot out{.i = 42};
    EXPECT_EQ(CLU_RT_int_from_to_by(&out, collect, &items, 3, 1, 0), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{3, 3}));
    EXPECT_EQ(out.i, 42);
}

TEST(Iterator, CharsIncludeNulAndHighBytes)
{
    Items items;
    auto *text = cluck::test::make(std::string("a\0\xff", 3));
    EXPECT_EQ(CLU_RT_string_chars(nullptr, collect_byte, &items, text), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{97, 0, 255}));
}

TEST(Iterator, SequenceUsesOneBasedIndexesAndByteElements)
{
    clu_slot seq;
    ASSERT_EQ(CLU_RT_sequence_fill(&seq, 2, 255, 1), CLU_RT_NORMAL);
    Items items;
    EXPECT_EQ(CLU_RT_sequence_indexes(nullptr, collect, &items, seq.p), CLU_RT_NORMAL);
    EXPECT_EQ(CLU_RT_sequence_elements(nullptr, collect_byte, &items, seq.p), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{1, 2, 255, 255}));
}

TEST(Iterator, ArrayFetchesAtOriginalIndexesAfterGrowthAndRebasing)
{
    clu_slot array;
    ASSERT_EQ(CLU_RT_array_fill(&array, -1, 2, 7, 8), CLU_RT_NORMAL);
    Items items;
    items.array = array.p;
    auto grow = [](void *env, const clu_slot *item) {
        auto &state = *static_cast<Items *>(env);
        if (state.values.empty()) {
            clu_slot out;
            EXPECT_EQ(CLU_RT_array_addh(&out, state.array, 9), CLU_RT_NORMAL);
            EXPECT_EQ(CLU_RT_array_set_low(&out, state.array, -2), CLU_RT_NORMAL);
        }
        return collect(env, item);
    };
    EXPECT_EQ(CLU_RT_array_elements(nullptr, grow, &items, array.p), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{7, 9}));
    items.values.clear();
    ASSERT_EQ(CLU_RT_array_fill(&array, -1, 2, 7, 8), CLU_RT_NORMAL);
    items.array = array.p;
    EXPECT_EQ(CLU_RT_array_indexes(nullptr, grow, &items, array.p), CLU_RT_NORMAL);
    EXPECT_EQ(items.values, (std::vector<int64_t>{-1, 0}));
}

TEST(Iterator, MissingNextIndexFailsUnlessBodyStopped)
{
    for (bool stop : {false, true}) {
        clu_slot array;
        ASSERT_EQ(CLU_RT_array_fill(&array, 1, 2, 7, 8), CLU_RT_NORMAL);
        Items items;
        items.array = array.p;
        items.limit = stop ? 1 : 2;
        auto shrink = [](void *env, const clu_slot *item) {
            clu_slot removed;
            EXPECT_EQ(CLU_RT_array_remh(&removed, static_cast<Items *>(env)->array), CLU_RT_NORMAL);
            return collect(env, item);
        };
        clu_slot out{.i = 42};
        const auto status = CLU_RT_array_elements(&out, shrink, &items, array.p);
        ASSERT_EQ(status, stop ? CLU_RT_NORMAL : CLU_RT_FAILURE);
        if (stop) {
            EXPECT_EQ(out.i, 42);
        } else {
            EXPECT_EQ(cluck::test::text_of(out.p), "unhandled exception: bounds");
        }
    }
}
} // namespace
