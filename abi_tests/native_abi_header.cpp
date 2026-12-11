#include <clu/abi.h>

#include <cstdint>
#include <type_traits>

static_assert(std::is_same_v<clu_status, std::uint32_t>);
static_assert(sizeof(clu_slot) == 8 && alignof(clu_slot) == 8);
static_assert(CLU_NORMAL == 0 && CLU_FAILURE == 1 && CLU_FIRST_SIGNAL == 2);
static_assert(std::is_same_v<clu_body, std::uint32_t (*)(void *, const clu_slot *)>);
static_assert(CLU_NEXT == 0 && CLU_STOP == 1);

extern "C" clu_status echo(clu_slot *out, const clu_string *string)
{
    out[0].p = const_cast<clu_string *>(string);
    return CLU_NORMAL;
}

extern "C" clu_status check(clu_slot *out, clu_foreign *object)
{
    static const clu_foreign_type type = {"check", nullptr};
    out[0].p = clu_foreign_payload(object, &type);
    return CLU_NORMAL;
}

// Compiles without a return only because clu_panic is noreturn.
extern "C" clu_status broken(clu_slot *, std::uint8_t)
{
    clu_panic("broken");
}
