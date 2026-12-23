#ifndef CLUCK_FILESYSTEM_H
#define CLUCK_FILESYSTEM_H

#include "outcome.h"

extern "C"
{
    uint32_t CLU_RT_working_dir(clu_slot *out);
    uint32_t CLU_RT_set_working_dir(clu_slot *out, const void *directory);
    uint32_t CLU_RT_delete_file(clu_slot *out, const void *file);
    uint32_t CLU_RT_rename_file(clu_slot *out, const void *from, const void *to);
    uint32_t CLU_RT_user_name(clu_slot *out);
}

#endif
