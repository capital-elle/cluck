#include <clu/abi.h>

#include <cstdint>
#include <type_traits>

static_assert(std::is_same_v<clu_value, std::uint64_t>);
static_assert(CLU_NATIVE_MODULE_V1_MIN_SIZE ==
              offsetof(clu_native_module_v1, reserved));

extern "C" const clu_native_module_v1 *CLU_ABI_CALL
clu_module_init_v1(void)
{
    static const clu_native_module_v1 module = {
        CLU_ABI_VERSION,
        sizeof(clu_native_module_v1),
        "test_cpp",
        0,
        0,
        nullptr,
        {nullptr, nullptr, nullptr, nullptr},
    };
    return &module;
}
