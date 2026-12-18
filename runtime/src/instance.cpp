#include "instance.h"

extern "C"
{
    const cluck::TypeDescriptor CLU_RT_type_null = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_bool = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_int = {.width = 8, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_real = {.width = 8, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_char = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_string = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_stream = {.width = 8, .possible_pointer = 1};
}
