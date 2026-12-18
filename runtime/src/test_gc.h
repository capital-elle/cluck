#ifndef CLUCK_TEST_GC_H
#define CLUCK_TEST_GC_H

#include <gc.h>
#include <gc_inline.h>
#include <gc_mark.h>

// What the collector knows about a runtime object, for tests only.
namespace cluck::test
{
enum class GcKind
{
    NotCollected,
    Scanned,
    PointerFree,
    Uncollectable,
    Other,
};

inline GcKind gc_kind(const void *object)
{
    if (object == nullptr || GC_base(const_cast<void *>(object)) != object) {
        return GcKind::NotCollected;
    }
    switch (GC_get_kind_and_size(object, nullptr)) {
    case GC_I_NORMAL:
        return GcKind::Scanned;
    case GC_I_PTRFREE:
        return GcKind::PointerFree;
    // bdwgc's public headers don't name this kind. It is UNCOLLECTABLE in
    // its private gc_priv.h, which GC_MALLOC_UNCOLLECTABLE allocates from.
    case 2:
        return GcKind::Uncollectable;
    default:
        return GcKind::Other;
    }
}

// Use up the collector's heap and stop it from growing or collecting, so that
// every later allocation fails. Both kinds of object are used up, because each
// has its own partly used blocks. So is every small size class: the collector
// adds a byte to each request, so powers of two alone skip some classes.
inline void exhaust_heap()
{
    GC_disable();
    GC_set_max_heap_size(GC_get_heap_size());
    for (size_t size = size_t{1} << 20; size > 0; size /= 2) {
        while (GC_MALLOC(size) != nullptr) {
        }
        while (GC_MALLOC_ATOMIC(size) != nullptr) {
        }
    }
    for (size_t size = 1; size <= 4096; size += 8) {
        while (GC_MALLOC(size) != nullptr) {
        }
        while (GC_MALLOC_ATOMIC(size) != nullptr) {
        }
    }
}

// Undo exhaust_heap, so later allocations can collect or grow the heap.
inline void restore_heap()
{
    GC_set_max_heap_size(0);
    GC_enable();
}
} // namespace cluck::test

#endif
