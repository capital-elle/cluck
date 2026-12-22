#ifndef CLUCK_FILE_NAME_H
#define CLUCK_FILE_NAME_H

#include "outcome.h"

extern "C"
{
    uint32_t CLU_RT_file_name_create(clu_slot *out, const void *dir, const void *name,
                                     const void *suffix, const void *other);
    uint32_t CLU_RT_file_name_parse(clu_slot *out, const void *path);
    uint32_t CLU_RT_file_name_unparse(clu_slot *out, const void *file);
    uint32_t CLU_RT_file_name_get_dir(clu_slot *out, const void *file);
    uint32_t CLU_RT_file_name_get_name(clu_slot *out, const void *file);
    uint32_t CLU_RT_file_name_get_suffix(clu_slot *out, const void *file);
    uint32_t CLU_RT_file_name_get_other(clu_slot *out, const void *file);
    uint32_t CLU_RT_file_name_make_output(clu_slot *out, const void *file, const void *suffix);
    uint32_t CLU_RT_file_name_make_temp(clu_slot *out, const void *dir, const void *program,
                                        const void *id);
    uint32_t CLU_RT_file_name_equal(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_file_name_copy(clu_slot *out, const void *file);
}

#endif
