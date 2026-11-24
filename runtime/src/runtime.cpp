#include "runtime.h"
#include "outcome.h"
#include "string_internal.h"

#include <gc.h>

#include <cinttypes>
#include <cstdio>
#include <cstdlib>

namespace
{
// The collector scans static storage, so this pointer keeps the message alive.
cluck::RuntimeString *out_of_memory = nullptr;

bool write_bytes(const void *bytes, size_t size, std::FILE *file)
{
    return std::fwrite(bytes, 1, size, file) == size;
}
} // namespace

uint32_t cluck::fail_out_of_memory(clu_slot *out)
{
    return fail(out, out_of_memory);
}

// Some platforms, macOS among them, need the collector initialized from the
// main program before anything is allocated. No CLU code is running yet that
// could handle a failure, so failing to build the message aborts.
extern "C" void CLU_RT_init(void)
{
    GC_INIT();
    static const char message[] = "out of memory";
    out_of_memory =
        cluck::new_string(reinterpret_cast<const uint8_t *>(message), sizeof(message) - 1);
    if (out_of_memory == nullptr) {
        std::fputs("cluck: out of memory at start-up\n", stderr);
        std::abort();
    }
}

// Output still buffered when the program ends is lost if the flush fails, so
// that is reported instead of the program's own status.
extern "C" int32_t CLU_RT_finish(int32_t status)
{
    if (std::fflush(stdout) != 0 || std::ferror(stdout)) {
        std::fputs("cluck: error writing to standard output\n", stderr);
        return 1;
    }
    return status;
}

// A CLU string has no terminator and may contain NUL bytes, so the message is
// written by its size rather than through %s.
extern "C" int32_t CLU_RT_uncaught_failure(const void *message)
{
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
