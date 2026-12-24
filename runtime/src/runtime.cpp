#include "runtime.h"
#include "outcome.h"
#include "stream_internal.h"
#include "string_internal.h"
#include "terminal.h"

#include <fcntl.h>
#include <gc.h>
#include <unistd.h>

#include <cinttypes>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <initializer_list>

namespace
{
// The collector scans static storage, so these pointers keep the messages
// alive.
cluck::RuntimeString *out_of_memory = nullptr;
cluck::RuntimeString *low_bound_overflow = nullptr;
cluck::RuntimeString *high_bound_overflow = nullptr;
cluck::RuntimeString *size_overflow = nullptr;
cluck::RuntimeString *unhandled_bounds = nullptr;

// No CLU code is running yet that could handle a failure, so failing to build
// a message aborts.
template <size_t N> cluck::RuntimeString *start_up_message(const char (&text)[N])
{
    cluck::RuntimeString *message =
        cluck::new_string(reinterpret_cast<const uint8_t *>(text), N - 1);
    if (message == nullptr) {
        std::fputs("cluck: out of memory at start-up\n", stderr);
        std::abort();
    }
    return message;
}

void ignore_finalized(void *, void *)
{
}

// bdwgc aborts if it can't allocate its finalizer table on the first registration, so
// clu_foreign_new couldn't fail cleanly under memory pressure. Registering and then removing a
// finalizer makes the table before any CLU code runs.
void create_finalizer_table()
{
    void *probe = GC_MALLOC_ATOMIC(1);
    if (probe == nullptr) {
        std::fputs("cluck: out of memory at start-up\n", stderr);
        std::abort();
    }
    GC_register_finalizer(probe, ignore_finalized, nullptr, nullptr, nullptr);
    GC_register_finalizer(probe, nullptr, nullptr, nullptr, nullptr);
}

// If the program starts without one of descriptors 0 to 2, the first file it opens would get that
// number, and using the standard stream would touch the file. Fill the gap with one that can't be
// used in the stream's direction, so using the stream still fails.
void reserve_standard_descriptors()
{
    for (int descriptor : {STDIN_FILENO, STDOUT_FILENO, STDERR_FILENO}) {
        if (fcntl(descriptor, F_GETFD) == -1) {
            // Without /dev/null, the next file opened would take this number.
            if (open("/dev/null", descriptor == STDIN_FILENO ? O_WRONLY : O_RDONLY) !=
                descriptor) {
                std::abort();
            }
        }
    }
}

bool write_bytes(const void *bytes, size_t size, std::FILE *file)
{
    return std::fwrite(bytes, 1, size, file) == size;
}
} // namespace

uint32_t cluck::fail_out_of_memory(clu_slot *out)
{
    return fail(out, out_of_memory);
}

uint32_t cluck::fail_low_bound_overflow(clu_slot *out)
{
    return fail(out, low_bound_overflow);
}

uint32_t cluck::fail_high_bound_overflow(clu_slot *out)
{
    return fail(out, high_bound_overflow);
}

uint32_t cluck::fail_unhandled_bounds(clu_slot *out)
{
    return fail(out, unhandled_bounds);
}

uint32_t cluck::fail_size_overflow(clu_slot *out)
{
    return fail(out, size_overflow);
}

// Some platforms, macOS among them, need the collector initialized from the
// main program before anything is allocated.
extern "C" void CLU_RT_init_v1(void)
{
    reserve_standard_descriptors();
    GC_INIT();
    out_of_memory = start_up_message("out of memory");
    low_bound_overflow = start_up_message("low bound overflow");
    high_bound_overflow = start_up_message("high bound overflow");
    size_overflow = start_up_message("size overflow");
    unhandled_bounds = start_up_message("unhandled exception: bounds");
    create_finalizer_table();
    // Writing to a pipe nobody reads then fails instead of killing the process; a buffered write
    // can still succeed, and the error appears only when the output is flushed.
    std::signal(SIGPIPE, SIG_IGN);
}

// Output still buffered when the program ends is lost if the flush fails, so
// that is reported instead of the program's own status.
extern "C" int32_t CLU_RT_finish(int32_t status)
{
    if (!cluck::restore_terminal()) {
        std::fputs("cluck: error restoring terminal\n", stderr);
        status = 1;
    }
    if (std::fflush(stdout) != 0 || std::ferror(stdout)) {
        std::fputs("cluck: error writing to standard output\n", stderr);
        return 1;
    }
    // The program may have left other streams open.
    if (std::fflush(nullptr) != 0 || cluck::unreported_flush_errors != 0) {
        std::fputs("cluck: error writing to a stream\n", stderr);
        return 1;
    }
    return status;
}

// A CLU string has no terminator and may contain NUL bytes, so the message is
// written by its size rather than through %s.
extern "C" int32_t CLU_RT_uncaught_failure(const void *message)
{
    cluck::restore_terminal();
    std::fflush(stdout);
    const auto *string = static_cast<const cluck::RuntimeString *>(message);
    static const char prefix[] = "failure: ";
    write_bytes(prefix, sizeof(prefix) - 1, stderr);
    write_bytes(cluck::string_bytes(string), static_cast<size_t>(string->size), stderr);
    write_bytes("\n", 1, stderr);
    return 1;
}

extern "C" void CLU_RT_bad_status(uint32_t status)
{
    std::fprintf(stderr, "cluck: internal error: invalid status %" PRIu32 "\n", status);
    std::abort();
}
