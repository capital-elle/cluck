#include "instance.h"

#include <gtest/gtest.h>

#include <set>

TEST(TypeDescriptorTest, BuiltInTypesHaveTheirSlotWidthAndScanning)
{
    struct Expected
    {
        const cluck::TypeDescriptor *type;
        uint8_t width;
        uint8_t possible_pointer;
    };
    const Expected expected[] = {
        {&CLU_RT_type_null, 1, 0},   {&CLU_RT_type_bool, 1, 0},   {&CLU_RT_type_char, 1, 0},
        {&CLU_RT_type_int, 8, 0},    {&CLU_RT_type_real, 8, 0},   {&CLU_RT_type_string, 8, 1},
        {&CLU_RT_type_stream, 8, 1},
    };
    std::set<const cluck::TypeDescriptor *> addresses;
    for (const Expected &e : expected) {
        EXPECT_EQ(e.type->width, e.width);
        EXPECT_EQ(e.type->possible_pointer, e.possible_pointer);
        addresses.insert(e.type);
    }
    EXPECT_EQ(addresses.size(), std::size(expected));
}
