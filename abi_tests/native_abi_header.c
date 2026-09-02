#include <clu/abi.h>

static clu_status CLU_ABI_CALL test_procedure(clu_call_v1 *call)
{
    call->result_count = 0;
    return CLU_STATUS_OK;
}

static const clu_native_export_v1 test_exports[] = {
    {
        .struct_size = sizeof(clu_native_export_v1),
        .kind = CLU_EXPORT_PROCEDURE,
        .name = "test",
        .procedure = test_procedure,
    },
};

static const clu_native_module_v1 test_module = {
    .abi_version = CLU_ABI_VERSION,
    .struct_size = sizeof(clu_native_module_v1),
    .module_name = "test",
    .export_count = 1,
    .exports = test_exports,
};

const clu_native_module_v1 *CLU_ABI_CALL clu_module_init_v1(void)
{
    return &test_module;
}

_Static_assert(sizeof(clu_value) == sizeof(uint64_t),
               "clu_value must be 64 bits");
_Static_assert(CLU_CALL_V1_MIN_SIZE == offsetof(clu_call_v1, reserved),
               "call-frame minimum size must end before reserved fields");
