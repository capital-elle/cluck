#ifndef CLUCK_STREAM_INTERNAL_H
#define CLUCK_STREAM_INTERNAL_H

#include <cstdio>

namespace cluck
{
struct RuntimeString;

struct RuntimeStream
{
    // Null once the stream is closed. It belongs to the C library, not the collector.
    std::FILE *file;
    // The path that was opened, or null if the program didn't open the stream by name.
    RuntimeString *path;
    bool readable;
    bool writable;
    // The errno of a failed flush that the program hasn't been told about, or 0.
    int flush_error;
};

// How many streams have a flush_error, for CLU_RT_finish.
extern int unreported_flush_errors;

// Returns nullptr if the stream can't be allocated.
RuntimeStream *new_stream(std::FILE *file, bool readable, bool writable);
} // namespace cluck

#endif
