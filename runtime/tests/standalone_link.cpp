#include "array.h"
#include "date.h"
#include "runtime.h"

#include <cstdint>

int main()
{
    CLU_RT_init_v1();
    clu_slot out[1]{};
    if (CLU_RT_now_utc(out) != CLU_RT_NORMAL) {
        return 1;
    }
    uint8_t input[] = {3, 5, 8};
    Array array = __Array_construct(0, input, 3, sizeof(uint8_t));
    const auto *data = static_cast<const uint8_t *>(array.data);
    return data && data[0] == 3 && data[1] == 5 && data[2] == 8 ? 0 : 1;
}
