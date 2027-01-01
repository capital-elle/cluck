#include "array.h"
#include "date.h"
#include "runtime.h"

int main()
{
    CLU_RT_init_v1();
    clu_slot out[1]{};
    if (CLU_RT_now_utc(out) != CLU_RT_NORMAL) {
        return 1;
    }
    if (CLU_RT_array_fill(out, 1, 3, 5, 1) != CLU_RT_NORMAL) {
        return 1;
    }
    void *array = out[0].p;
    if (CLU_RT_array_fetch(out, array, 3) != CLU_RT_NORMAL) {
        return 1;
    }
    return out[0].b == 5 ? 0 : 1;
}
