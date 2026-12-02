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
} // namespace cluck::test

#endif
