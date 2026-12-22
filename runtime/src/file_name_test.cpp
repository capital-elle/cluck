#include "file_name.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <cstdlib>
#include <regex>
#include <string>

namespace
{
using namespace cluck::test;

void *parse(const std::string &path)
{
    return normal([&](clu_slot *out) { return CLU_RT_file_name_parse(out, make(path)); }).p;
}

std::string read_string(uint32_t (*op)(clu_slot *, const void *), const void *file)
{
    return text_of(normal([&](clu_slot *out) { return op(out, file); }).p);
}

TEST(FileNameTest, ComponentsAndBothRoundTrips)
{
    struct Example
    {
        const char *input, *dir, *name, *suffix, *other, *path;
    };
    const Example cases[] = {
        {"/usr/snyder/doc/refman.r", "/usr/snyder/doc", "refman", "r", "",
         "/usr/snyder/doc/refman.r"},
        {"archive.tar.gz", "", "archive", "tar", "gz", "archive.tar.gz"},
        {"a.b.c.d", "", "a", "b", "c.d", "a.b.c.d"},
        {".profile", "", "", "profile", "", ".profile"},
        {"duck.", "", "duck.", "", "", "duck."},
        {"a..b", "", "a", "", "b", "a..b"},
        {"a.b..", "", "a", "b..", "", "a.b.."},
        {"///", "/", "", "", "", "/"},
        {"", "", "", "", "", ""},
        {"a//.././b///", "a/.././b", "", "", "", "a/.././b/"},
        {"/x y\xff", "/", "x y\xff", "", "", "/x y\xff"},
    };
    for (const auto &c : cases) {
        SCOPED_TRACE(c.input);
        auto *file = parse(c.input);
        EXPECT_EQ(gc_kind(file), GcKind::Scanned);
        EXPECT_EQ(read_string(CLU_RT_file_name_get_dir, file), c.dir);
        EXPECT_EQ(read_string(CLU_RT_file_name_get_name, file), c.name);
        EXPECT_EQ(read_string(CLU_RT_file_name_get_suffix, file), c.suffix);
        EXPECT_EQ(read_string(CLU_RT_file_name_get_other, file), c.other);
        auto path = read_string(CLU_RT_file_name_unparse, file);
        EXPECT_EQ(path, c.path);
        auto *created = normal([&](clu_slot *out) {
                            return CLU_RT_file_name_create(out, make(c.dir), make(c.name),
                                                           make(c.suffix), make(c.other));
                        }).p;
        for (auto *other : {created, parse(path)}) {
            EXPECT_TRUE(normal_bool(
                [&](clu_slot *out) { return CLU_RT_file_name_equal(out, file, other); }));
        }
        EXPECT_EQ(normal([&](clu_slot *out) { return CLU_RT_file_name_copy(out, file); }).p, file);
    }
    EXPECT_FALSE(normal_bool(
        [](clu_slot *out) { return CLU_RT_file_name_equal(out, parse("a"), parse("./a")); }));
}

TEST(FileNameTest, RejectsAmbiguousComponentsAndInvalidBytes)
{
    clu_slot out{};
    auto *empty = make("");
    auto *nul = make(std::string("a\0b", 3));
    EXPECT_EQ(CLU_RT_file_name_parse(&out, nul), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_file_name_create(&out, nul, empty, empty, empty), CLU_RT_FIRST_SIGNAL);
    for (auto *bad : {nul, make("a/b")}) {
        EXPECT_EQ(CLU_RT_file_name_create(&out, empty, bad, empty, empty), CLU_RT_FIRST_SIGNAL);
        EXPECT_EQ(CLU_RT_file_name_create(&out, empty, empty, bad, empty), CLU_RT_FIRST_SIGNAL);
        EXPECT_EQ(CLU_RT_file_name_create(&out, empty, empty, empty, bad), CLU_RT_FIRST_SIGNAL);
    }
    EXPECT_EQ(CLU_RT_file_name_create(&out, empty, make("a."), make("b"), empty),
              CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_file_name_create(&out, empty, make("a.b"), empty, empty), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_file_name_create(&out, empty, make("a"), make("b"), make(".")),
              CLU_RT_FIRST_SIGNAL);
}

#if GTEST_HAS_DEATH_TEST
TEST(FileNameDeathTest, EmbeddedNulSignalsBadFormatEvenWhenTheHeapIsFull)
{
    auto *nul = make(std::string("a\0b", 3));
    auto *text = make("x");
    auto *file = parse("x");
    EXPECT_EXIT(
        {
            exhaust_heap();
            clu_slot out{};
            bool rejected =
                CLU_RT_file_name_parse(&out, nul) == CLU_RT_FIRST_SIGNAL &&
                CLU_RT_file_name_create(&out, text, nul, text, text) == CLU_RT_FIRST_SIGNAL &&
                CLU_RT_file_name_make_output(&out, file, nul) == CLU_RT_FIRST_SIGNAL &&
                CLU_RT_file_name_make_temp(&out, nul, text, text) == CLU_RT_FIRST_SIGNAL;
            std::exit(rejected ? 0 : 1);
        },
        testing::ExitedWithCode(0), "");
}
#endif

TEST(FileNameTest, OutputReplacesOnlyTheSuffixAndDefaultsMissingNames)
{
    auto output = [](const char *input, const char *suffix) {
        auto *file = parse(input);
        auto *result = normal([&](clu_slot *out) {
                           return CLU_RT_file_name_make_output(out, file, make(suffix));
                       }).p;
        EXPECT_EQ(read_string(CLU_RT_file_name_unparse, file), input);
        return read_string(CLU_RT_file_name_unparse, result);
    };
    EXPECT_EQ(output("missing/pond.clu.3", "o"), "missing/pond.o.3");
    EXPECT_EQ(output("archive.tar.gz", ""), "archive..gz");
    EXPECT_EQ(output(".profile", "o"), "output.o");
    EXPECT_EQ(output("", "o"), "output.o");
    EXPECT_EQ(output("/", "o"), "/output.o");
    EXPECT_EQ(output("duck.", ""), "duck.");
    EXPECT_EQ(output("/tmp/", "txt"), "/tmp/output.txt");
    EXPECT_EQ(output(".", "txt"), "./output.txt");
    EXPECT_EQ(output("dir/..", ""), "dir/../output");
    clu_slot out{};
    for (auto *bad : {make(".o"), make("a/b"), make(std::string("x\0y", 3))}) {
        EXPECT_EQ(CLU_RT_file_name_make_output(&out, parse("x"), bad), CLU_RT_FIRST_SIGNAL);
    }
    EXPECT_EQ(CLU_RT_file_name_make_output(&out, parse("duck."), make("o")), CLU_RT_FIRST_SIGNAL);
}

TEST(FileNameTest, TempNamesUseThePreferredDirectoryAndASeparateRandomPart)
{
    auto temp = [](const char *dir) {
        return normal([&](clu_slot *out) {
                   return CLU_RT_file_name_make_temp(out, make(dir), make("duck"), make("nest"));
               })
            .p;
    };
    auto *file = temp("a//b/");
    EXPECT_EQ(read_string(CLU_RT_file_name_get_dir, file), "a/b");
    auto name = read_string(CLU_RT_file_name_get_name, file);
    EXPECT_TRUE(std::regex_match(name, std::regex("_duck-nest-cluck-tmp-[0-9a-f]{32}")));
    EXPECT_EQ(read_string(CLU_RT_file_name_unparse, file), "a/b/" + name);
    EXPECT_NE(read_string(CLU_RT_file_name_get_name, temp("a/b")), name);
    EXPECT_EQ(read_string(CLU_RT_file_name_get_dir, temp("")), "");
    clu_slot out{};
    for (auto *bad : {make("a.b"), make("../x"), make(std::string("x\0y", 3))}) {
        EXPECT_EQ(CLU_RT_file_name_make_temp(&out, make(""), bad, make("id")), CLU_RT_FIRST_SIGNAL);
        EXPECT_EQ(CLU_RT_file_name_make_temp(&out, make(""), make("p"), bad), CLU_RT_FIRST_SIGNAL);
    }
}
} // namespace
