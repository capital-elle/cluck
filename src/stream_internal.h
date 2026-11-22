#ifndef CLUCK_STREAM_INTERNAL_H
#define CLUCK_STREAM_INTERNAL_H

#include <cstdio>

namespace cluck
{
struct RuntimeStream
{
    std::FILE *file;
};

RuntimeStream *new_stream(std::FILE *file);
} // namespace cluck

#endif
