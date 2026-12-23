#include "filesystem.h"
#include "file_name.h"
#include "test_gc.h"
#include "test_ops.h"
#include "test_strings.h"

#include <gtest/gtest.h>

#include <pwd.h>
#include <unistd.h>

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <string>

namespace
{
namespace fs = std::filesystem;
using namespace cluck::test;

void *parse(const std::string &path)
{
    return normal([&](clu_slot *out) { return CLU_RT_file_name_parse(out, make(path)); }).p;
}

class FilesystemTest : public testing::Test
{
  protected:
    void SetUp() override
    {
        std::string path = fs::canonical(fs::temp_directory_path()) / "cluck_files-XXXXXX";
        ASSERT_NE(mkdtemp(path.data()), nullptr);
        directory = path;
        fs::current_path(directory);
    }

    void TearDown() override
    {
        fs::current_path(original);
        if (!directory.empty()) {
            fs::remove_all(directory);
        }
    }

    fs::path original = fs::current_path();
    fs::path directory;
};

TEST_F(FilesystemTest, RelativeNamesFollowTheWorkingDirectoryAtUse)
{
    auto *file = parse("note");
    fs::create_directory("sub");
    std::ofstream("note") << "keep";
    std::ofstream("sub/note") << "delete";
    clu_slot out{};
    ASSERT_EQ(CLU_RT_set_working_dir(&out, make("sub")), CLU_RT_NORMAL);
    ASSERT_EQ(CLU_RT_set_working_dir(&out, make("")), CLU_RT_NORMAL);
    auto *current = normal(CLU_RT_working_dir).p;
    EXPECT_EQ(gc_kind(current), GcKind::PointerFree);
    EXPECT_EQ(text_of(current), directory / "sub");
    EXPECT_EQ(CLU_RT_delete_file(&out, file), CLU_RT_NORMAL);
    EXPECT_FALSE(fs::exists(directory / "sub/note"));
    EXPECT_TRUE(fs::exists(directory / "note"));
}

TEST_F(FilesystemTest, InvalidAndMissingDirectoriesLeaveTheDirectoryUnchanged)
{
    fs::create_directory("sub");
    clu_slot out{};
    EXPECT_EQ(CLU_RT_set_working_dir(&out, make(std::string("sub\0x", 5))), CLU_RT_FIRST_SIGNAL);
    ASSERT_EQ(CLU_RT_set_working_dir(&out, make("missing")), CLU_RT_FIRST_SIGNAL + 1);
    EXPECT_EQ(gc_kind(out.p), GcKind::PointerFree);
    EXPECT_FALSE(text_of(out.p).empty());
    EXPECT_EQ(fs::current_path(), directory);
}

TEST_F(FilesystemTest, OnlyAMissingLeafIsHarmless)
{
    fs::create_directory("sub");
    clu_slot out{};
    EXPECT_EQ(CLU_RT_delete_file(&out, parse("missing")), CLU_RT_NORMAL);
    EXPECT_EQ(CLU_RT_delete_file(&out, parse("sub/missing")), CLU_RT_NORMAL);
    ASSERT_EQ(CLU_RT_delete_file(&out, parse("missing/file")), CLU_RT_FIRST_SIGNAL);
    EXPECT_FALSE(text_of(out.p).empty());
    EXPECT_EQ(CLU_RT_delete_file(&out, parse("")), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_delete_file(&out, parse("missing/")), CLU_RT_FIRST_SIGNAL);
    EXPECT_EQ(CLU_RT_delete_file(&out, parse("sub")), CLU_RT_FIRST_SIGNAL);
    EXPECT_TRUE(fs::is_directory("sub"));
}

TEST_F(FilesystemTest, RenameAcrossDirectoriesPreservesContents)
{
    fs::create_directory("sub");
    std::ofstream("old") << "message";
    auto *from = parse("old");
    auto *to = parse("sub/new");
    clu_slot out{};
    ASSERT_EQ(CLU_RT_rename_file(&out, from, to), CLU_RT_NORMAL);
    EXPECT_FALSE(fs::exists("old"));
    std::string contents;
    std::ifstream("sub/new") >> contents;
    EXPECT_EQ(contents, "message");
    ASSERT_EQ(CLU_RT_rename_file(&out, from, to), CLU_RT_FIRST_SIGNAL);
    EXPECT_FALSE(text_of(out.p).empty());
}

TEST(UserNameTest, IdentifiesTheEffectiveUser)
{
    auto *name = normal(CLU_RT_user_name).p;
    EXPECT_EQ(gc_kind(name), GcKind::PointerFree);
    EXPECT_FALSE(text_of(name).empty());
    if (auto *entry = getpwuid(geteuid()); entry && entry->pw_name && *entry->pw_name) {
        EXPECT_EQ(text_of(name), entry->pw_name);
    }
}
} // namespace
