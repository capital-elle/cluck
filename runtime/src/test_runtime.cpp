#include "runtime.h"

#include <gtest/gtest.h>

// Starts the runtime once per test binary, as a compiled program's main() does.
namespace
{
class RuntimeEnvironment : public ::testing::Environment
{
  public:
    void SetUp() override
    {
        CLU_RT_init_v2();
    }
};

[[maybe_unused]] ::testing::Environment *const runtime_environment =
    ::testing::AddGlobalTestEnvironment(new RuntimeEnvironment);
} // namespace
