#include "istream.h"
#include "array.h"
#include "array_internal.h"
#include "date.h"
#include "file_name.h"
#include "record.h"
#include "stream_internal.h"
#include "string_internal.h"

#include <sys/stat.h>

#include <bit>
#include <cmath>
#include <cstdio>
#include <cstring>

namespace
{
using namespace cluck;
constexpr uint32_t encode_error = CLU_FIRST_SIGNAL;
constexpr uint32_t end_of_file = CLU_FIRST_SIGNAL;
constexpr uint32_t decode_error = CLU_FIRST_SIGNAL + 1;

enum Kind : uint8_t
{
    Null = 0x01,
    Bool = 0x02,
    Int = 0x03,
    Real = 0x04,
    Char = 0x05,
    String = 0x06,
    FileName = 0x07,
    Date = 0x08,
    ArrayKind = 0x09,
    Sequence = 0x0a,
    Record = 0x0b,
    Struct = 0x0c,
    Oneof = 0x0d,
    Variant = 0x0e,
    Component = 0xff,
};

// Share a budget across nested calls, including calls back through compiled CLU.
struct Image
{
    RuntimeStream *stream;
    clu_slot *out;
    uint32_t status = CLU_NORMAL;

    Image(void *handle, clu_slot *result)
        : stream(static_cast<RuntimeStream *>(handle)), out(result)
    {
        if (stream->image_depth++ == 0) {
            stream->image_budget = 64 * 1024 * 1024;
        }
    }

    ~Image() { --stream->image_depth; }

    bool charge(size_t bytes)
    {
        if (bytes > stream->image_budget) {
            return false;
        }
        stream->image_budget -= bytes;
        return true;
    }

    bool error(uint32_t code, const char *message)
    {
        status = signal_message(out, code, message);
        return false;
    }

    bool bad() { return error(decode_error, "bad format"); }

    bool write(const void *data, size_t size)
    {
        if (!stream->file || !stream->writable) {
            return error(encode_error, "stream is not open for writing");
        }
        if (std::fwrite(data, 1, size, stream->file) != size || std::ferror(stream->file)) {
            std::clearerr(stream->file);
            return error(encode_error, "image write failed");
        }
        return true;
    }

    bool read(void *data, size_t size, bool first = false)
    {
        if (!stream->file || !stream->readable) {
            return error(decode_error, "stream is not open for reading");
        }
        if (std::fread(data, 1, size, stream->file) == size) {
            return true;
        }
        if (std::ferror(stream->file)) {
            std::clearerr(stream->file);
            return error(decode_error, "image read failed");
        }
        if (first) {
            status = end_of_file;
            return false;
        }
        return bad();
    }

    bool put(uint8_t byte) { return write(&byte, 1); }

    bool expect(Kind kind)
    {
        uint8_t byte;
        return read(&byte, 1, kind != Component) && (byte == kind || bad());
    }

    bool put_word(uint64_t word)
    {
        uint8_t bytes[8];
        for (auto &byte : bytes) {
            byte = static_cast<uint8_t>(word);
            word >>= 8;
        }
        return write(bytes, sizeof(bytes));
    }

    bool get_word(uint64_t &word)
    {
        uint8_t bytes[8];
        if (!read(bytes, sizeof(bytes))) {
            return false;
        }
        word = 0;
        for (unsigned i = 0; i < 8; ++i) {
            word |= uint64_t{bytes[i]} << (8 * i);
        }
        return true;
    }

    bool get_int(int64_t &value)
    {
        uint64_t bits;
        if (!get_word(bits)) {
            return false;
        }
        value = std::bit_cast<int64_t>(bits);
        return true;
    }

    bool available(uint64_t size)
    {
        struct stat info;
        const auto position = ftello(stream->file);
        if (position < 0 || fstat(fileno(stream->file), &info) != 0) {
            return error(decode_error, "cannot determine image size");
        }
        return (position <= info.st_size &&
                size <= static_cast<uint64_t>(info.st_size - position)) || bad();
    }

    bool put_string(const void *handle)
    {
        const auto *s = static_cast<const RuntimeString *>(handle);
        if (!charge(sizeof(RuntimeString) + s->size)) {
            return error(encode_error, "image too large");
        }
        return put_word(s->size) && write(string_bytes(s), s->size);
    }

    bool get_string(uint64_t max_size = SIZE_MAX)
    {
        uint64_t size;
        if (!get_word(size)) {
            return false;
        }
        if (size > max_size || size > SIZE_MAX - sizeof(RuntimeString) ||
            !charge(sizeof(RuntimeString) + size)) {
            return bad();
        }
        if (!available(size)) {
            return false;
        }
        auto *s = alloc_string(size);
        if (!s) {
            status = fail_out_of_memory(out);
            return false;
        }
        if (!read(string_bytes(s), size)) {
            return false;
        }
        out->p = s;
        return true;
    }
};
} // namespace

extern "C" uint32_t CLU_RT_null_encode(clu_slot *out, bool, void *stream)
{
    Image image(stream, out);
    image.put(Null);
    return image.status;
}

extern "C" uint32_t CLU_RT_null_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(Null)) {
        out->b = 0;
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_bool_encode(clu_slot *out, bool value, void *stream)
{
    Image image(stream, out);
    if (image.put(Bool)) {
        image.put(value);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_bool_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(Bool) && image.read(&out->b, 1) && out->b > 1) {
        image.bad();
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_char_encode(clu_slot *out, uint8_t value, void *stream)
{
    Image image(stream, out);
    if (image.put(Char)) {
        image.put(value);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_char_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(Char)) {
        image.read(&out->b, 1);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_int_encode(clu_slot *out, int64_t value, void *stream)
{
    Image image(stream, out);
    if (image.put(Int)) {
        image.put_word(value);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_int_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(Int)) {
        image.get_int(out->i);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_real_encode(clu_slot *out, double value, void *stream)
{
    Image image(stream, out);
    if (image.put(Real)) {
        image.put_word(std::bit_cast<uint64_t>(value));
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_real_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    uint64_t bits;
    if (image.expect(Real) && image.get_word(bits)) {
        out->r = std::bit_cast<double>(bits);
        if (out->r != 0 && !std::isnormal(out->r)) {
            image.bad();
        }
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_string_encode(clu_slot *out, const void *value, void *stream)
{
    Image image(stream, out);
    if (image.put(String)) {
        image.put_string(value);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_string_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(String)) {
        image.get_string();
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_file_name_encode(clu_slot *out, const void *value, void *stream)
{
    Image image(stream, out);
    if (image.put(FileName)) {
        CLU_RT_file_name_unparse(out, value);
        image.put_string(out->p);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_file_name_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (image.expect(FileName) && image.get_string()) {
        image.status = CLU_RT_file_name_parse(out, out->p);
        if (image.status > CLU_FAILURE) {
            image.bad();
        }
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_date_encode(clu_slot *out, const void *value, void *stream)
{
    Image image(stream, out);
    clu_slot fields[8];
    CLU_RT_date_get_all_with_fold(fields, value);
    if (!image.put(Date)) {
        return image.status;
    }
    for (int i = 0; i < 6; ++i) {
        if (!image.put_word(fields[i].i)) {
            return image.status;
        }
    }
    if (image.put_string(fields[6].p)) {
        image.put(fields[7].i);
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_date_decode(clu_slot *out, void *stream)
{
    Image image(stream, out);
    if (!image.expect(Date)) {
        return image.status;
    }
    int64_t f[6];
    for (auto &value : f) {
        if (!image.get_int(value)) {
            return image.status;
        }
    }
    uint8_t fold;
    if (image.get_string(255) && image.read(&fold, 1)) {
        image.status = CLU_RT_date_create_with_fold(out, f[0], f[1], f[2], f[3], f[4], f[5],
                                                    out->p, fold);
        if (image.status > CLU_FAILURE) {
            image.bad();
        }
    }
    return image.status;
}

extern "C" uint32_t CLU_RT_unsupported_encode(clu_slot *out, const void *, void *)
{
    return signal_message(out, encode_error, "type has no image representation");
}

extern "C" uint32_t CLU_RT_unsupported_decode(clu_slot *out, void *)
{
    return signal_message(out, decode_error, "type has no image representation");
}

namespace
{
Kind kind_of(const Instance &owner)
{
    if (owner.definition == &CLU_RT_definition_array) {
        return ArrayKind;
    }
    if (owner.definition == &CLU_RT_definition_sequence) {
        return Sequence;
    }
    if (owner.definition == &CLU_RT_definition_record) {
        return Record;
    }
    if (owner.definition == &CLU_RT_definition_struct) {
        return Struct;
    }
    return owner.definition == &CLU_RT_definition_oneof ? Oneof : Variant;
}

bool fits(Image &image, uint64_t count)
{
    return image.stream->image_depth <= 1024 && count <= (SIZE_MAX - 64) / 8 &&
           image.charge(64 + 8 * count);
}

uint32_t encode_child(Image &image, const RoutineRecord &op, uint64_t value)
{
    if (!image.put(Component)) {
        return image.status;
    }
    using Encode = uint32_t (*)(clu_slot *, Instance *, uint64_t, uint64_t);
    return std::bit_cast<Encode>(op.entry)(image.out, op.instance, value,
                                          reinterpret_cast<uintptr_t>(image.stream));
}

bool decode_child(Image &image, const RoutineRecord &op)
{
    if (!image.expect(Component)) {
        return false;
    }
    using Decode = uint32_t (*)(clu_slot *, Instance *, uint64_t);
    image.status = std::bit_cast<Decode>(op.entry)(image.out, op.instance,
                                                  reinterpret_cast<uintptr_t>(image.stream));
    if (image.status == end_of_file) {
        return image.bad();
    }
    return image.status == CLU_NORMAL;
}

const TypeDescriptor &element(const Instance &inst)
{
    return *reinterpret_cast<const TypeDescriptor *>(inst.actuals[0].word);
}
} // namespace

extern "C" uint32_t CLU_RT_image_encode(clu_slot *out, Instance *inst, uint64_t value,
                                        uint64_t handle)
{
    Image image(reinterpret_cast<void *>(handle), out);
    const Instance &owner = *inst->enclosing;
    const auto kind = kind_of(owner);
    const bool indexed = kind == ArrayKind || kind == Sequence;
    const bool tagged = kind == Oneof || kind == Variant;
    auto *array = reinterpret_cast<const RuntimeArray *>(value);
    auto *fields = reinterpret_cast<const clu_slot *>(value);
    const uint64_t count = indexed ? static_cast<uint64_t>(array->size)
                                   : tagged ? 1 : owner.actual_count / 2;
    if (!fits(image, count)) {
        return signal_message(out, encode_error, "image too large or deeply nested");
    }
    if (!image.put(kind) || (kind == ArrayKind && !image.put_word(array->low)) ||
        !image.put_word(tagged ? fields[0].i : count)) {
        return image.status;
    }
    if (tagged) {
        uint64_t payload;
        std::memcpy(&payload, fields + 1, sizeof(payload));
        return encode_child(image, *inst->operations[fields[0].i], payload);
    }

    // A child can mutate its parent before the next callback, even removing an array element.
    if (kind == ArrayKind) {
        if (CLU_RT_array_copy1(out, array) != CLU_NORMAL) {
            return CLU_FAILURE;
        }
        array = static_cast<const RuntimeArray *>(out->p);
    } else if (kind == Record) {
        if (CLU_RT_shallow_copy(out, inst, value) != CLU_NORMAL) {
            return CLU_FAILURE;
        }
        fields = static_cast<const clu_slot *>(out->p);
    }
    for (uint64_t i = 0; i < count; ++i) {
        uint64_t word;
        if (indexed) {
            clu_slot item;
            read_element(&item, array, i);
            word = load_word(item, element(*inst));
        } else {
            word = load_word(fields[i], component(owner, i));
        }
        auto status = encode_child(image, *inst->operations[indexed ? 0 : i], word);
        if (status != CLU_NORMAL) {
            return status;
        }
    }
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_image_decode(clu_slot *out, Instance *inst, uint64_t handle)
{
    Image image(reinterpret_cast<void *>(handle), out);
    const Instance &owner = *inst->enclosing;
    const auto kind = kind_of(owner);
    const bool indexed = kind == ArrayKind || kind == Sequence;
    const bool tagged = kind == Oneof || kind == Variant;
    int64_t low = 1;
    uint64_t header;
    if (!image.expect(kind) || (kind == ArrayKind && !image.get_int(low)) ||
        !image.get_word(header)) {
        return image.status;
    }
    const uint64_t count = tagged ? 1 : header;
    if (!fits(image, count) || (tagged && header >= owner.actual_count / 2) ||
        (!indexed && !tagged && count != owner.actual_count / 2) ||
        (indexed && high_bound_overflows(low, static_cast<int64_t>(count)))) {
        return signal_message(out, decode_error, "bad format");
    }
    if (!image.available(count)) {
        return image.status;
    }
    const auto status = indexed ? new_array(out, low, count, element(*inst).width)
                                : allocate_object(out, owner, tagged ? 2 : count);
    if (status != CLU_NORMAL) {
        return status;
    }
    void *object = out->p;
    for (uint64_t i = 0; i < count; ++i) {
        const auto index = indexed ? 0 : tagged ? header : i;
        if (!decode_child(image, *inst->operations[index])) {
            return image.status;
        }
        if (indexed) {
            write_element(static_cast<RuntimeArray *>(object), i, load_word(*out, element(*inst)));
        } else {
            auto *fields = static_cast<clu_slot *>(object);
            const auto &type = component(owner, index);
            uint64_t word = load_word(*out, type);
            if (tagged) {
                fields[0].i = static_cast<int64_t>(index);
                std::memcpy(fields + 1, &word, sizeof(word));
            } else {
                store_word(fields[i], type, word);
            }
        }
    }
    out->p = object;
    return CLU_NORMAL;
}
