#ifndef CLUCK_STREAM_H
#define CLUCK_STREAM_H

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    void *CLU_RT_stream_primary_output(void);
    void CLU_RT_stream_puts(void *stream, const void *string);
    void CLU_RT_stream_putl(void *stream, const void *string);
}
#endif
