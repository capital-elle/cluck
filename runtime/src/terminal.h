#ifndef CLUCK_TERMINAL_H
#define CLUCK_TERMINAL_H

#include <cstdio>
#include <string_view>

namespace cluck
{
struct RuntimeString;
struct RuntimeStream;

enum class KeyMode { none, raw, echoed, silent };

struct Terminal
{
    const RuntimeString *prompt;
    char *unfinished;
    size_t length;
    // Typeahead received outside canonical mode still needs editing on the next read.
    unsigned char *pending;
    size_t first;
    size_t last;
    KeyMode pending_mode;
    KeyMode queued_mode;
};

struct TerminalInput
{
    int fd;
    bool buffered;
    bool eof;
    unsigned char *bytes;
    size_t capacity;
    size_t next;
    size_t end;
    // Bytes beyond end belong to an unfinished nonblocking read.
    size_t draft_end;
};

bool same_terminal(int first, int second);
bool attach_terminal(RuntimeStream *stream);
void detach_terminal(RuntimeStream *stream);
void set_terminal_prompt(RuntimeStream *stream, const RuntimeString *prompt);
bool terminal_output(RuntimeStream *stream, std::string_view text, bool image);
int terminal_byte(RuntimeStream *stream, bool image, const std::string_view *unit);
bool restore_terminal(Terminal *terminal = nullptr, bool image = false);
} // namespace cluck

#endif
