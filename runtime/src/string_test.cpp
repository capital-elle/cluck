#include "array.h"
#include "array_internal.h"
#include "clu_string.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstdint>
#include <limits>
#include <string>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
std::string elements_of(const cluck::RuntimeArray *array)
{
    return std::string(static_cast<const char *>(array->elements),
                       static_cast<size_t>(array->size));
}

void expect_order(const std::string &lhs_text, const std::string &rhs_text, int expected)
{
    const auto *a = make(lhs_text);
    const auto *b = make(rhs_text);
    EXPECT_EQ(cluck::test::string_lt(a, b), expected < 0);
    EXPECT_EQ(cluck::test::string_le(a, b), expected <= 0);
    EXPECT_EQ(cluck::test::string_ge(a, b), expected >= 0);
    EXPECT_EQ(cluck::test::string_gt(a, b), expected > 0);

    EXPECT_EQ(cluck::test::string_lt(b, a), expected > 0);
    EXPECT_EQ(cluck::test::string_le(b, a), expected >= 0);
    EXPECT_EQ(cluck::test::string_ge(b, a), expected <= 0);
    EXPECT_EQ(cluck::test::string_gt(b, a), expected < 0);
}
} // namespace

TEST(StringRuntimeTest, SizeAndEmptyCountBytes)
{
    const auto *empty = make("");
    EXPECT_EQ(cluck::test::string_size(empty), 0);
    EXPECT_TRUE(cluck::test::string_empty(empty));

    const auto *with_nul = make(std::string("a\0b", 3));
    EXPECT_EQ(cluck::test::string_size(with_nul), 3);
    EXPECT_FALSE(cluck::test::string_empty(with_nul));

    const auto *utf8 = make("\xc3\xa9");
    EXPECT_EQ(cluck::test::string_size(utf8), 2);
    EXPECT_FALSE(cluck::test::string_empty(utf8));
}

TEST(StringRuntimeTest, FetchIsOneBasedAndReadsRawBytes)
{
    const auto *string = make(std::string("a\0b\xff", 4));
    EXPECT_EQ(cluck::test::string_fetch(string, 1), 'a');
    EXPECT_EQ(cluck::test::string_fetch(string, 2), 0x00);
    EXPECT_EQ(cluck::test::string_fetch(string, 3), 'b');
    EXPECT_EQ(cluck::test::string_fetch(string, 4), 0xff);
}

TEST(StringRuntimeTest, IndexcFindsFirstMatchingByteOrZero)
{
    const auto *repeated = make("banana");
    EXPECT_EQ(cluck::test::string_indexc('b', repeated), 1);
    EXPECT_EQ(cluck::test::string_indexc('a', repeated), 2);
    EXPECT_EQ(cluck::test::string_indexc('z', repeated), 0);

    const auto *with_nul = make(std::string("a\0b\xff", 4));
    EXPECT_EQ(cluck::test::string_indexc('\0', with_nul), 2);
    EXPECT_EQ(cluck::test::string_indexc('b', with_nul), 3);
    EXPECT_EQ(cluck::test::string_indexc(0xff, with_nul), 4);

    EXPECT_EQ(cluck::test::string_indexc('a', make("")), 0);
}

TEST(StringRuntimeTest, IndexsFindsFirstSubstringOrZero)
{
    const auto *text = make("xabab");
    EXPECT_EQ(cluck::test::string_indexs(make("ab"), text), 2);
    EXPECT_EQ(cluck::test::string_indexs(make("bab"), text), 3);
    EXPECT_EQ(cluck::test::string_indexs(make("xz"), text), 0);
    EXPECT_EQ(cluck::test::string_indexs(make("xabab!"), text), 0);
    EXPECT_EQ(cluck::test::string_indexs(make(""), text), 1);

    const auto *empty = make("");
    EXPECT_EQ(cluck::test::string_indexs(make(""), empty), 1);
    EXPECT_EQ(cluck::test::string_indexs(make("a"), empty), 0);

    EXPECT_EQ(cluck::test::string_indexs(make("aab"), make("aaab")), 2);

    const auto *with_nul = make(std::string("a\0c\0b", 5));
    EXPECT_EQ(cluck::test::string_indexs(make(std::string("\0b", 2)), with_nul), 4);
    EXPECT_EQ(cluck::test::string_indexs(make(std::string("a\0b", 3)), with_nul), 0);
}

TEST(StringRuntimeTest, ComparisonsUseUnsignedLexicographicOrder)
{
    expect_order("", "", 0);
    expect_order(std::string("a\0b", 3), std::string("a\0b", 3), 0);

    expect_order("a", "\xff", -1);
    expect_order("\x7f", "\x80", -1);
    expect_order("", "a", -1);
    expect_order("ab", "abc", -1);
    expect_order(std::string("a\0", 2), std::string("a\0\0", 3), -1);
    expect_order(std::string("a\0b", 3), std::string("a\0c", 3), -1);
}

TEST(StringRuntimeTest, EqualComparesSizeAndAllBytes)
{
    const auto *s = make(std::string("a\0b", 3));
    EXPECT_TRUE(cluck::test::string_equal(s, s));
    EXPECT_TRUE(cluck::test::string_equal(s, make(std::string("a\0b", 3))));
    EXPECT_TRUE(cluck::test::string_equal(make(""), make("")));

    EXPECT_FALSE(cluck::test::string_equal(make("ab"), make("abc")));
    EXPECT_FALSE(cluck::test::string_equal(make(""), make("a")));
    EXPECT_FALSE(cluck::test::string_equal(s, make(std::string("a\0c", 3))));
}

TEST(StringRuntimeTest, CopyReturnsSamePointer)
{
    const auto *text = make("hello");
    EXPECT_EQ(cluck::test::string_copy(text), text);

    const auto *empty = make("");
    EXPECT_EQ(cluck::test::string_copy(empty), empty);
}

TEST(StringRuntimeTest, C2sBuildsSingleByteStringIncludingNulAndHighBytes)
{
    EXPECT_EQ(text_of(cluck::test::string_c2s('a')), "a");
    EXPECT_EQ(text_of(cluck::test::string_c2s('\0')), std::string("\0", 1));
    EXPECT_EQ(text_of(cluck::test::string_c2s(0xff)), std::string("\xff", 1));
}

TEST(StringRuntimeTest, ConcatJoinsBytesAndPreservesInputs)
{
    const auto *lhs = make(std::string("a\0b", 3));
    const auto *rhs = make(std::string("\0c\xff", 3));
    const void *joined = cluck::test::string_concat(lhs, rhs);
    EXPECT_EQ(text_of(joined), std::string("a\0b\0c\xff", 6));
    EXPECT_NE(joined, lhs);
    EXPECT_NE(joined, rhs);
    EXPECT_EQ(text_of(lhs), std::string("a\0b", 3));
    EXPECT_EQ(text_of(rhs), std::string("\0c\xff", 3));
    EXPECT_EQ(text_of(cluck::test::string_concat(lhs, lhs)), std::string("a\0ba\0b", 6));

    const auto *empty = make("");
    EXPECT_EQ(text_of(cluck::test::string_concat(empty, lhs)), std::string("a\0b", 3));
    EXPECT_EQ(text_of(cluck::test::string_concat(lhs, empty)), std::string("a\0b", 3));
    EXPECT_EQ(text_of(cluck::test::string_concat(empty, empty)), "");
}

TEST(StringRuntimeTest, AppendAddsByteAtEnd)
{
    const auto *s = make(std::string("a\0", 2));
    const void *appended = cluck::test::string_append(s, 'b');
    EXPECT_EQ(text_of(appended), std::string("a\0b", 3));
    EXPECT_NE(appended, s);
    EXPECT_EQ(text_of(s), std::string("a\0", 2));

    EXPECT_EQ(text_of(cluck::test::string_append(make(""), '\0')), std::string("\0", 1));
    EXPECT_EQ(text_of(cluck::test::string_append(make("a"), 0xff)), std::string("a\xff", 2));
}

TEST(StringRuntimeTest, ConcatAndAppendRejectSizesPastIntMaxAsOutOfMemory)
{
    const cluck::RuntimeString max_str{std::numeric_limits<int64_t>::max()};
    const cluck::RuntimeString one_byte{1};
    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_string_concat(out, &max_str, &one_byte), CLU_RT_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "out of memory");
    EXPECT_EQ(CLU_RT_string_append(out, &max_str, 'x'), CLU_RT_FAILURE);
    EXPECT_EQ(text_of(out[0].p), "out of memory");
}

TEST(StringRuntimeTest, RestReturnsSuffixFromOneBasedIndex)
{
    const auto *s = make(std::string("a\0bc", 4));
    EXPECT_EQ(text_of(cluck::test::string_rest(s, 1)), std::string("a\0bc", 4));
    EXPECT_EQ(text_of(cluck::test::string_rest(s, 2)), std::string("\0bc", 3));
    EXPECT_EQ(text_of(cluck::test::string_rest(s, 4)), "c");
    EXPECT_EQ(text_of(cluck::test::string_rest(s, 5)), "");
    EXPECT_EQ(text_of(cluck::test::string_rest(make(""), 1)), "");
}

TEST(StringRuntimeTest, SubstrClampsToRemainingBytesAndAllowsEndPlusOne)
{
    const auto *s = make(std::string("a\0bcd", 5));
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 1, 2)), std::string("a\0", 2));
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 2, 3)), std::string("\0bc", 3));
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 4, 10)), "cd");
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 4, std::numeric_limits<int64_t>::max())), "cd");
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 3, 0)), "");
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 6, 0)), "");
    EXPECT_EQ(text_of(cluck::test::string_substr(s, 6, 5)), "");
    EXPECT_EQ(text_of(cluck::test::string_substr(make(""), 1, 0)), "");
    EXPECT_EQ(text_of(cluck::test::string_substr(make(""), 1, 3)), "");
}

TEST(StringRuntimeTest, S2acCopiesEveryByteIntoAnArrayFromOne)
{
    const std::string text("a\0b\xff", 4);
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(make(text)));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 4);
    EXPECT_EQ(array->elem_size, 1);
    EXPECT_EQ(elements_of(array), text);
}

TEST(StringRuntimeTest, S2acOfTheEmptyStringIsAnEmptyArray)
{
    const auto *empty = make("");
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(empty));
    EXPECT_EQ(array->low, 1);
    EXPECT_EQ(array->size, 0);
    EXPECT_EQ(array->elem_size, 1);
    // Arrays are mutable, so each call must return a new one.
    EXPECT_NE(cluck::test::string_s2ac(empty), array);
}

TEST(StringRuntimeTest, Ac2sIgnoresTheLowBound)
{
    void *array = cluck::test::array_create(-3, 1);
    for (char c : std::string("x\0y", 3)) {
        cluck::test::array_constructor_addh(array, static_cast<uint8_t>(c));
    }
    EXPECT_EQ(text_of(cluck::test::string_ac2s(array)), std::string("x\0y", 3));
    EXPECT_EQ(text_of(cluck::test::string_ac2s(cluck::test::array_create(5, 1))), "");
}

TEST(StringRuntimeTest, StringsDoNotShareStorageWithArrays)
{
    const auto *string = make("ab");
    void *array = cluck::test::string_s2ac(string);
    cluck::test::array_constructor_addh(array, 'c');
    static_cast<uint8_t *>(static_cast<cluck::RuntimeArray *>(array)->elements)[0] = 'z';
    EXPECT_EQ(text_of(string), "ab");

    const void *copy = cluck::test::string_ac2s(array);
    cluck::test::array_constructor_addh(array, 'd');
    EXPECT_EQ(text_of(copy), "zbc");
}

TEST(StringRuntimeTest, StringsComeFromTheCollector)
{
    using cluck::test::gc_kind;
    using cluck::test::GcKind;
    const auto *string = make("abc");
    EXPECT_EQ(gc_kind(string), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_c2s('x')), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_concat(string, make("de"))), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_append(string, 'd')), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_rest(string, 2)), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_substr(string, 1, 2)), GcKind::PointerFree);
    EXPECT_EQ(gc_kind(cluck::test::string_ac2s(cluck::test::string_s2ac(string))), GcKind::PointerFree);
    const auto *array = static_cast<cluck::RuntimeArray *>(cluck::test::string_s2ac(string));
    EXPECT_EQ(gc_kind(array), GcKind::Scanned);
    EXPECT_EQ(gc_kind(array->elements), GcKind::PointerFree);
}

#if GTEST_HAS_DEATH_TEST
TEST(StringRuntimeDeathTest, FetchOutOfBoundsAborts)
{
    const auto *text = make("ab");
    EXPECT_DEATH(cluck::test::string_fetch(text, 0), "CLU string runtime: fetch: bounds");
    EXPECT_DEATH(cluck::test::string_fetch(text, 3), "CLU string runtime: fetch: bounds");
    EXPECT_DEATH(cluck::test::string_fetch(text, std::numeric_limits<int64_t>::min()),
                 "CLU string runtime: fetch: bounds");
    EXPECT_DEATH(cluck::test::string_fetch(text, std::numeric_limits<int64_t>::max()),
                 "CLU string runtime: fetch: bounds");
    EXPECT_DEATH(cluck::test::string_fetch(make(""), 1), "CLU string runtime: fetch: bounds");
}

TEST(StringRuntimeDeathTest, Ac2sOfAWideArrayAborts)
{
    EXPECT_DEATH(cluck::test::string_ac2s(cluck::test::array_create(1, 8)), "array of one-byte elements");
}

TEST(StringRuntimeDeathTest, RestOutOfBoundsAborts)
{
    const auto *text = make("ab");
    EXPECT_DEATH(cluck::test::string_rest(text, 0), "CLU string runtime: rest: bounds");
    EXPECT_DEATH(cluck::test::string_rest(text, 4), "CLU string runtime: rest: bounds");
    EXPECT_DEATH(cluck::test::string_rest(text, std::numeric_limits<int64_t>::min()),
                 "CLU string runtime: rest: bounds");
    EXPECT_DEATH(cluck::test::string_rest(text, std::numeric_limits<int64_t>::max()),
                 "CLU string runtime: rest: bounds");
    EXPECT_DEATH(cluck::test::string_rest(make(""), 2), "CLU string runtime: rest: bounds");
}

TEST(StringRuntimeDeathTest, SubstrInvalidArgsAbort)
{
    const auto *text = make("ab");
    EXPECT_DEATH(cluck::test::string_substr(text, 0, 1), "CLU string runtime: substr: bounds");
    EXPECT_DEATH(cluck::test::string_substr(text, 4, 0), "CLU string runtime: substr: bounds");
    EXPECT_DEATH(cluck::test::string_substr(text, std::numeric_limits<int64_t>::min(), 0),
                 "CLU string runtime: substr: bounds");
    EXPECT_DEATH(cluck::test::string_substr(text, std::numeric_limits<int64_t>::max(), 0),
                 "CLU string runtime: substr: bounds");
    EXPECT_DEATH(cluck::test::string_substr(make(""), 2, 0), "CLU string runtime: substr: bounds");

    EXPECT_DEATH(cluck::test::string_substr(text, 1, -1),
                 "CLU string runtime: substr: negative_size");
    EXPECT_DEATH(cluck::test::string_substr(text, 3, -1),
                 "CLU string runtime: substr: negative_size");
    EXPECT_DEATH(cluck::test::string_substr(text, 1, std::numeric_limits<int64_t>::min()),
                 "CLU string runtime: substr: negative_size");
    // Bounds is checked before negative_size.
    EXPECT_DEATH(cluck::test::string_substr(text, 0, -1), "CLU string runtime: substr: bounds");
    EXPECT_DEATH(cluck::test::string_substr(text, 4, -1), "CLU string runtime: substr: bounds");
}
#endif
