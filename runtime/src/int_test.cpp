#include "int.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <limits>
#include <string>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
constexpr int64_t min_int = std::numeric_limits<int64_t>::min();
constexpr int64_t max_int = std::numeric_limits<int64_t>::max();

int64_t parse(const std::string &text)
{
    return cluck::test::int_parse(make(text));
}
} // namespace

TEST(IntRuntimeTest, UnparseWritesAnIntegerLiteral)
{
    EXPECT_EQ(text_of(cluck::test::int_unparse(0)), "0");
    EXPECT_EQ(text_of(cluck::test::int_unparse(42)), "42");
    EXPECT_EQ(text_of(cluck::test::int_unparse(-7)), "-7");
    EXPECT_EQ(text_of(cluck::test::int_unparse(min_int)), "-9223372036854775808");
    EXPECT_EQ(text_of(cluck::test::int_unparse(max_int)), "9223372036854775807");
}

TEST(IntRuntimeTest, ParseAcceptsASignAndLeadingZeros)
{
    EXPECT_EQ(parse("0"), 0);
    EXPECT_EQ(parse("-0"), 0);
    EXPECT_EQ(parse("+15"), 15);
    EXPECT_EQ(parse("-15"), -15);
    EXPECT_EQ(parse("007"), 7);
    EXPECT_EQ(parse("-9223372036854775808"), min_int);
    EXPECT_EQ(parse("9223372036854775807"), max_int);
}

TEST(IntRuntimeTest, ParseUndoesUnparse)
{
    for (int64_t value : {min_int, min_int + 1, int64_t{-10}, int64_t{-1}, int64_t{0}, int64_t{1},
                          int64_t{10}, max_int - 1, max_int}) {
        EXPECT_EQ(cluck::test::int_parse(cluck::test::int_unparse(value)), value);
    }
}

TEST(IntRuntimeTest, ParseOfAnythingButAnIntegerLiteralSignalsBadFormat)
{
    clu_slot out[1] = {};
    for (const std::string &text :
         {std::string(""), std::string("+"), std::string("-"), std::string("+-1"),
          std::string(" 1"), std::string("1 "), std::string("1.0"), std::string("1e3"),
          std::string("0x10"), std::string("1\0", 2), std::string("99999999999999999999x")}) {
        EXPECT_EQ(CLU_RT_int_parse(out, make(text)), 2u) << '"' << text << '"';
    }
}

TEST(IntRuntimeTest, ParseOutsideTheIntRangeSignalsOverflow)
{
    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_int_parse(out, make("9223372036854775808")), 3u);
    EXPECT_EQ(CLU_RT_int_parse(out, make("-9223372036854775809")), 3u);
    EXPECT_EQ(CLU_RT_int_parse(out, make("100000000000000000000")), 3u);
}
