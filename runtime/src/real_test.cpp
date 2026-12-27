#include "real.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cfenv>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <random>
#include <string>

using cluck::test::make;
using cluck::test::text_of;

namespace
{
double parse(const std::string &text)
{
    return cluck::test::real_parse(make(text));
}

std::string unparse(double value)
{
    return text_of(cluck::test::real_unparse(value));
}

std::string format(decltype(CLU_RT_e_form) *form, double value, int64_t whole, int64_t fraction)
{
    auto result = cluck::test::normal(
        [&](clu_slot *out) { return form(out, value, whole, fraction); });
    EXPECT_EQ(cluck::test::gc_kind(result.p), cluck::test::GcKind::PointerFree);
    return text_of(result.p);
}

// The exact decimal values of DBL_MAX and DBL_MIN.
const std::string exact_max =
    "1797693134862315708145274237317043567980705675258449965989174768031572607800"
    "2853876058955863276687817154045895351438246423432132688946418276846754670353"
    "7516986049910576551282076245490090389328944075868508455133942304583236903222"
    "9481658085593321233482747978262041447231687381771809192998812504040261841248"
    "58368";
const std::string exact_min =
    "2.22507385850720138309023271733240406421921598046233183055332741688720443481"
    "3918195854283159012511020564067339731035811005152434161553460108856012385377"
    "7188211307779935320023304796101474425836360719215650469425037342083752508066"
    "5061665815894872049117996859163964850063590877011830487479978088775374994945"
    "1580451605050915399856582470818645113537935804992115981085766051992433352114"
    "3523901487956996095912888916029926415110634663133936634775865130293717620473"
    "2563178148566435087212282863764204484681140761391147706280168985324411002416"
    "1447421618567166150540154285084716752901903161322778896729707373123334086988"
    "9831750678388469260927739779728586596549410913690954061364675687023986783152"
    "90680984617210924625396728515625e-308";

uint64_t bits_of(double value)
{
    uint64_t bits;
    std::memcpy(&bits, &value, sizeof(bits));
    return bits;
}
} // namespace

TEST(RealRuntimeTest, UnparseWritesIntegralValuesWithNoFraction)
{
    EXPECT_EQ(unparse(0.0), "0.");
    EXPECT_EQ(unparse(-0.0), "0.");
    EXPECT_EQ(unparse(3.0), "3.");
    EXPECT_EQ(unparse(-0x1p63), "-9223372036854775808.");
    EXPECT_EQ(unparse(1.5e16), "15000000000000000.");
}

TEST(RealRuntimeTest, UnparseDropsLeadingAndTrailingZeros)
{
    EXPECT_EQ(unparse(0.5), ".5");
    EXPECT_EQ(unparse(-0.1), "-.1");
    EXPECT_EQ(unparse(123.25), "123.25");
    EXPECT_EQ(unparse(1234567890123456.5), "1234567890123456.5");
}

TEST(RealRuntimeTest, UnparseUsesStandardFormOutsideMaxWidth)
{
    EXPECT_EQ(unparse(0.05), "5.e-002");
    EXPECT_EQ(unparse(-0.0125), "-1.25e-002");
    EXPECT_EQ(unparse(0x1p63), "9.223372036854776e+018");
    EXPECT_EQ(unparse(-(0x1p63 + 2048.0)), "-9.223372036854778e+018");
    EXPECT_EQ(unparse(1e20), "1.e+020");
    EXPECT_EQ(unparse(-1e20), "-1.e+020");
    EXPECT_EQ(unparse(std::numeric_limits<double>::max()), "1.7976931348623157e+308");
    EXPECT_EQ(unparse(-std::numeric_limits<double>::max()), "-1.7976931348623157e+308");
    EXPECT_EQ(unparse(std::numeric_limits<double>::min()), "2.2250738585072014e-308");
}

TEST(RealRuntimeTest, ParseAcceptsRealAndIntegerLiterals)
{
    EXPECT_EQ(parse("3.14"), 3.14);
    EXPECT_EQ(parse("3.14E0"), 3.14);
    EXPECT_EQ(parse("3e-2"), 0.03);
    EXPECT_EQ(parse(".0314E+2"), 3.14);
    EXPECT_EQ(parse("3."), 3.0);
    EXPECT_EQ(parse(".14"), 0.14);
    EXPECT_EQ(parse("+2"), 2.0);
    EXPECT_EQ(parse("-007.5"), -7.5);
    EXPECT_EQ(bits_of(parse("-0.0")), bits_of(-0.0));
    EXPECT_EQ(parse("0e-99999999999999999999"), 0.0);
}

TEST(RealRuntimeTest, ParseAcceptsExactValuesUpToTheBounds)
{
    // These round to the bounds and are inside them. The bounds' exact values
    // are 1.797693134862315708...e308 and 2.225073858507201383...e-308.
    EXPECT_EQ(parse("1.7976931348623157e308"), std::numeric_limits<double>::max());
    EXPECT_EQ(parse("2.2250738585072014e-308"), std::numeric_limits<double>::min());
    EXPECT_EQ(parse(exact_max), std::numeric_limits<double>::max());
    EXPECT_EQ(parse(exact_min), std::numeric_limits<double>::min());
    // A long mantissa's exponent cancels against where its first digit is.
    EXPECT_EQ(parse("0." + std::string(400, '0') + "15e401"), 1.5);
}

TEST(RealRuntimeTest, ParseUndoesUnparse)
{
    std::mt19937_64 random(79);
    for (int i = 0; i < 100000; ++i) {
        uint64_t bits = random();
        double value;
        std::memcpy(&value, &bits, sizeof(value));
        if (!std::isnormal(value)) {
            continue;
        }
        ASSERT_EQ(bits_of(parse(unparse(value))), bits) << unparse(value);
    }
    for (double value : {0.0, 1.0, 0.1, 1e16, 1e17, 0x1p63, -0x1p63, 0x1p64,
                         std::numeric_limits<double>::max(), std::numeric_limits<double>::min()}) {
        ASSERT_EQ(bits_of(parse(unparse(value))), bits_of(value)) << unparse(value);
    }
}

TEST(RealRuntimeTest, ExponentIsThePowerOfTenOfTheFirstDigit)
{
    using cluck::test::real_exponent;
    EXPECT_EQ(real_exponent(1.0), 0);
    EXPECT_EQ(real_exponent(9.5), 0);
    EXPECT_EQ(real_exponent(10.0), 1);
    EXPECT_EQ(real_exponent(0.5), -1);
    EXPECT_EQ(real_exponent(-250.0), 2);
    EXPECT_EQ(real_exponent(std::numeric_limits<double>::max()), 308);
    EXPECT_EQ(real_exponent(std::numeric_limits<double>::min()), -308);
    // The doubles nearest 1e23 and 1e-6 are just below those powers of ten,
    // although log10 rounds to them.
    EXPECT_EQ(real_exponent(1e23), 22);
    EXPECT_EQ(real_exponent(1e-6), -7);
}

TEST(RealRuntimeTest, MantissaIsTheExactQuotientRounded)
{
    using cluck::test::real_mantissa;
    EXPECT_EQ(bits_of(real_mantissa(0.0)), bits_of(0.0));
    EXPECT_EQ(bits_of(real_mantissa(-0.0)), bits_of(0.0));
    EXPECT_EQ(real_mantissa(250.0), 2.5);
    EXPECT_EQ(real_mantissa(-0.05), -5.0);
    // Dividing by the nearest double to the power of ten would round twice,
    // and 1e-308 isn't even a normal double.
    EXPECT_EQ(real_mantissa(7.26249580091599e-28), 7.26249580091599);
    EXPECT_EQ(real_mantissa(std::numeric_limits<double>::min()), 2.2250738585072014);
    // The exact quotient, 9.99999999999999954..., is nearer to 10 than to
    // any smaller double.
    EXPECT_EQ(real_mantissa(1e-6), 10.0);
}

TEST(RealRuntimeTest, ExponentOfZeroSignalsUndefined)
{
    clu_slot out[1] = {};
    EXPECT_EQ(CLU_RT_real_exponent(out, 0.0), 2u);
    EXPECT_EQ(CLU_RT_real_exponent(out, -0.0), 2u);
}

TEST(RealRuntimeTest, ParseOfAnythingButALiteralSignalsBadFormat)
{
    clu_slot out[1] = {};
    for (const std::string &text :
         {std::string(""), std::string("+"), std::string("."), std::string("e5"),
          std::string("1e"), std::string("1e+"), std::string("1..2"), std::string("1.5x"),
          std::string(" 1"), std::string("1 "), std::string("inf"), std::string("nan"),
          std::string("0x1p3"), std::string("1e5.0"), std::string("1\0", 2),
          std::string("1e99999999999999999999x")}) {
        EXPECT_EQ(CLU_RT_real_parse(out, make(text)), 2u) << '"' << text << '"';
    }
}

TEST(RealRuntimeTest, ParseAboveRealMaxSignalsOverflow)
{
    clu_slot out[1] = {};
    // One more in the last of DBL_MAX's 309 digits.
    EXPECT_EQ(CLU_RT_real_parse(out, make(exact_max.substr(0, exact_max.size() - 1) + "9")), 3u);
    // This rounds to DBL_MAX, but its exact value is larger.
    EXPECT_EQ(CLU_RT_real_parse(out, make("1.7976931348623158e308")), 3u);
    EXPECT_EQ(CLU_RT_real_parse(out, make("-1e99999999999999999999")), 3u);
}

TEST(RealRuntimeTest, ParseBelowRealMinSignalsUnderflow)
{
    clu_slot out[1] = {};
    // One less in the last of DBL_MIN's 715 significant digits.
    EXPECT_EQ(CLU_RT_real_parse(out, make(exact_min.substr(0, exact_min.size() - 6) + "4e-308")),
              4u);
    // This rounds to DBL_MIN, but its exact value is smaller.
    EXPECT_EQ(CLU_RT_real_parse(out, make("2.2250738585072013e-308")), 4u);
    // A subnormal, then a value that rounds to zero.
    EXPECT_EQ(CLU_RT_real_parse(out, make("1e-310")), 4u);
    EXPECT_EQ(CLU_RT_real_parse(out, make("-1e-400")), 4u);
    // An exponent too big for an int64_t still gives the right signal.
    EXPECT_EQ(
        CLU_RT_real_parse(out, make("1" + std::string(1000, '0') + "e-9999999999999999999999")),
        4u);
}

#if GTEST_HAS_DEATH_TEST
TEST(RealRuntimeDeathTest, UnparseOfAnInfinityOrNanAborts)
{
    EXPECT_DEATH(unparse(std::numeric_limits<double>::infinity()), "no literal");
    EXPECT_DEATH(unparse(std::numeric_limits<double>::quiet_NaN()), "no literal");
}
#endif

TEST(RealRuntimeTest, EFormAdjustsExponentForWidthAndCarry)
{
    EXPECT_EQ(format(CLU_RT_e_form, 9.96, 1, 1), "1.0e+001");
    EXPECT_EQ(format(CLU_RT_e_form, -1.25, 3, 0), "-125e-002");
    EXPECT_EQ(format(CLU_RT_e_form, 125.0, 0, 4), ".1250e+003");
    EXPECT_EQ(format(CLU_RT_e_form, 1.0, 1001, 0), "1" + std::string(1000, '0') + "e-1000");
    EXPECT_EQ(format(CLU_RT_e_form, -0.0, 2, 2), "00.00e+000");
    EXPECT_EQ(format(CLU_RT_e_form, std::numeric_limits<double>::min(), 1, 2), "2.23e-308");
}

TEST(RealRuntimeTest, FFormChecksWidthAfterRounding)
{
    EXPECT_EQ(format(CLU_RT_f_form, 9.99, 5, 1), "10.0");
    EXPECT_EQ(format(CLU_RT_f_form, -0.5, 0, 3), "-.500");
    EXPECT_EQ(format(CLU_RT_f_form, -0.001, 1, 2), "-0.00");
    EXPECT_EQ(format(CLU_RT_f_form, -0.0, 1, 2), "0.00");
    EXPECT_EQ(format(CLU_RT_f_form, 0.0, 0, 1), ".0");
    EXPECT_EQ(format(CLU_RT_f_form, 0.75, 1, 0), "1.");
    EXPECT_EQ(format(CLU_RT_f_form, 0.5, 1, 0), "1.");
    // The nearest double to 1.005 lies just below the halfway point.
    EXPECT_EQ(format(CLU_RT_f_form, 1.005, 1, 2), "1.00");
    EXPECT_EQ(format(CLU_RT_f_form, 0.125, INT64_MAX, 2), "0.13");
    clu_slot out{};
    EXPECT_EQ(CLU_RT_f_form(&out, 9.99, 1, 1), 3u);
    EXPECT_EQ(CLU_RT_f_form(&out, 0.99, 0, 1), 3u);
}

TEST(RealRuntimeTest, GFormSwitchesAtBothLimitsAndOnCarry)
{
    EXPECT_EQ(format(CLU_RT_g_form, 0.0, 0, 2), ".00");
    EXPECT_EQ(format(CLU_RT_g_form, 0.125, 2, 5), "0.12500");
    EXPECT_EQ(format(CLU_RT_g_form, 0.0125, 2, 5), "1.3e-002");
    EXPECT_EQ(format(CLU_RT_g_form, 99.0, 2, 4), "99.0000");
    EXPECT_EQ(format(CLU_RT_g_form, 100.0, 2, 4), "1e+002");
    EXPECT_EQ(format(CLU_RT_g_form, 99.99999, 2, 4), "1e+002");
    clu_slot out{};
    EXPECT_EQ(CLU_RT_g_form(&out, 100.0, 2, 3), 3u);
    EXPECT_EQ(CLU_RT_g_form(&out, 9.99, 1, 1), 3u);
    // The original exponent selects exponential form even though fixed would round to 0.1.
    EXPECT_EQ(CLU_RT_g_form(&out, 0.0999, 1, 1), 3u);
}

TEST(RealRuntimeTest, FormsRejectIllegalWidthsWithoutOverflow)
{
    clu_slot out{};
    for (auto form : {CLU_RT_e_form, CLU_RT_f_form, CLU_RT_g_form}) {
        EXPECT_EQ(form(&out, 1.0, -1, 2), 2u);
        EXPECT_EQ(form(&out, 1.0, 2, -1), 2u);
        EXPECT_EQ(form(&out, 1.0, 0, 0), 2u);
        EXPECT_EQ(form(&out, 1.0, INT64_MAX, INT64_MAX), CLU_RT_FAILURE);
    }
    EXPECT_EQ(CLU_RT_g_form(&out, 0.01, INT64_MAX, 1), CLU_RT_FAILURE);
}

TEST(RealRuntimeTest, FormsRoundTiesAwayFromZeroRegardlessOfTheRoundingMode)
{
    const int original = std::fegetround();
    for (int mode : {FE_DOWNWARD, FE_UPWARD}) {
        EXPECT_EQ(std::fesetround(mode), 0);
        EXPECT_EQ(format(CLU_RT_e_form, 1.25, 1, 1), "1.3e+000");
        EXPECT_EQ(format(CLU_RT_f_form, -1.25, 1, 1), "-1.3");
    }
    EXPECT_EQ(std::fesetround(original), 0);
}
