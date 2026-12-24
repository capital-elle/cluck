#ifndef CLUCK_STREAM_INTERNAL_H
#define CLUCK_STREAM_INTERNAL_H

#include <cstddef>
#include <cstdint>
#include <cstdio>

namespace cluck
{
struct RuntimeString;
struct Terminal;
struct TerminalInput;

struct RuntimeStream
{
    // Exactly one of file, input and output is set while the stream is open.
    std::FILE *file;
    const RuntimeString *input;
    uint8_t *output;
    // Next byte to read on string input, or the number of bytes collected on string output.
    size_t position;
    size_t capacity;
    // The path that was opened, or null if the program didn't open the stream by name.
    RuntimeString *path;
    bool readable;
    bool writable;
    // The number of the line that the next character read is on, counting from 1.
    int64_t line;
    // The errno of a failed flush that the program hasn't been told about, or 0.
    int flush_error;
    Terminal *terminal;
    TerminalInput *terminal_input;
    bool output_buffered;
    RuntimeStream *next_terminal_stream;

    bool closed() const
    {
        return file == nullptr && input == nullptr && output == nullptr;
    }
};

// How many streams have a flush_error, for CLU_RT_finish.
extern int unreported_flush_errors;

// Returns nullptr if the stream can't be allocated.
RuntimeStream *new_stream(std::FILE *file, bool readable, bool writable);
} // namespace cluck

#endif
