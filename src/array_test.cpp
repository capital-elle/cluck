#include "array.h"

#include <gtest/gtest.h>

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