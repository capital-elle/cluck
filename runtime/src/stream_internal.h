#ifndef CLUCK_STREAM_INTERNAL_H
#define CLUCK_STREAM_INTERNAL_H

#include <cstdio>

namespace cluck
{
struct RuntimeStream
{
    std::FILE *file;
};

// Returns nullptr if the stream can't be allocated.
RuntimeStream *new_stream(std::FILE *file);
} // namespace cluck

#endif
