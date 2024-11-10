#include "array.h"

#include <gtest/gtest.h>

TEST(ArrayTest, u8_construct)
{
    uint8_t data[] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
    Array arr = __Array_u8_construct(0, data, 10);
    ASSERT_EQ(arr.low_bound, 0);
    ASSERT_EQ(arr.high_bound, 9);
    ASSERT_EQ(arr.capacity, 10);
    ASSERT_NE(arr.data, nullptr);
    uint8_t *data_ptr = static_cast<uint8_t *>(arr.data);
    ASSERT_EQ(data_ptr[0], 1);
    ASSERT_EQ(data_ptr[9], 10);
}

TEST(ArrayTest, u64_construct)
{
    uint64_t data[] = {11, 22, 33, 44, 55, 66, 77, 88, 99, 100};
    Array arr = __Array_u64_construct(0, data, 10);
    ASSERT_EQ(arr.low_bound, 0);
    ASSERT_EQ(arr.high_bound, 9);
    ASSERT_EQ(arr.capacity, 10);
    ASSERT_NE(arr.data, nullptr);
    uint64_t *data_ptr = static_cast<uint64_t *>(arr.data);
    ASSERT_EQ(data_ptr[0], 11);
    ASSERT_EQ(data_ptr[9], 100);
}

TEST(ArrayTest, usize_construct)
{
    size_t data[] = {1024, 2048, 4096};
    Array arr = __Array_u64_construct(0, data, 3);
    ASSERT_EQ(arr.low_bound, 0);
    ASSERT_EQ(arr.high_bound, 2);
    ASSERT_EQ(arr.capacity, 3);
    ASSERT_NE(arr.data, nullptr);
    size_t *data_ptr = static_cast<size_t *>(arr.data);
    ASSERT_EQ(data_ptr[0], 1024);
    ASSERT_EQ(data_ptr[2], 4096);
}