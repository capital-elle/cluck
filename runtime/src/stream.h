#ifndef CLUCK_STREAM_H
#define CLUCK_STREAM_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_stream_open(clu_slot *out, const void *name, const void *mode);
    uint32_t CLU_RT_stream_get_date(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_set_date(clu_slot *out, void *stream, const void *date);
    uint32_t CLU_RT_stream_get_name(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_create_input(clu_slot *out, const void *string);
    uint32_t CLU_RT_stream_create_output(clu_slot *out);
    uint32_t CLU_RT_stream_get_contents(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_primary_input(clu_slot *out);
    uint32_t CLU_RT_stream_primary_output(clu_slot *out);
    uint32_t CLU_RT_stream_error_output(clu_slot *out);
    uint32_t CLU_RT_stream_can_read(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_can_write(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_is_closed(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_is_terminal(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_getc(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_getc_image(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_peekc(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_empty(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_getl(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_gets(clu_slot *out, void *stream, const void *terminators);
    uint32_t CLU_RT_stream_getbuf(clu_slot *out, void *stream, const void *terminators);
    uint32_t CLU_RT_stream_get_prompt(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_set_prompt(clu_slot *out, void *stream, const void *prompt);
    uint32_t CLU_RT_stream_get_input_buffered(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_get_output_buffered(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_set_input_buffered(clu_slot *out, void *stream, bool buffered);
    uint32_t CLU_RT_stream_set_output_buffered(clu_slot *out, void *stream, bool buffered);
    uint32_t CLU_RT_stream_putc(clu_slot *out, void *stream, uint8_t c);
    uint32_t CLU_RT_stream_putc_image(clu_slot *out, void *stream, uint8_t c);
    uint32_t CLU_RT_stream_puts(clu_slot *out, void *stream, const void *string);
    uint32_t CLU_RT_stream_putl(clu_slot *out, void *stream, const void *string);
    uint32_t CLU_RT_stream_putzero(clu_slot *out, void *stream, const void *string, int64_t width);
    uint32_t CLU_RT_stream_putleft(clu_slot *out, void *stream, const void *string, int64_t width);
    uint32_t CLU_RT_stream_putright(clu_slot *out, void *stream, const void *string,
                                    int64_t width);
    uint32_t CLU_RT_stream_putspace(clu_slot *out, void *stream, int64_t width);
    uint32_t CLU_RT_stream_get_lineno(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_set_lineno(clu_slot *out, const void *stream, int64_t line);
    uint32_t CLU_RT_stream_get_line_length(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_get_page_length(clu_slot *out, const void *stream);
    uint32_t CLU_RT_stream_reset(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_flush(clu_slot *out, void *stream);
    uint32_t CLU_RT_stream_close(clu_slot *out, void *stream);
}
#endif
