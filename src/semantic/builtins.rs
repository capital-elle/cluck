//! The built-in operation table: every operation of a built-in type that the compiler knows, with
//! its signature, the signals it can raise, and how code generation implements it.
//!
//! # libcluck
//!
//! An operation that isn't inline is a plain C function in libcluck, the runtime, which is linked
//! with the object files at the final gcc/clang step. These functions are private to the compiler
//! and runtime. Native code uses the functions in `include/clu/abi.h` instead, which
//! `cluck_internals/native-abi.md` specifies.
//!
//! ## Symbol names
//!
//! Type operations use `CLU_RT_<type>_<operation>`, such as `CLU_RT_array_create` for
//! `array$create`. Runtime procedures use `CLU_RT_<name>` and are registered in `library.rs`.
//! The uppercase letters guarantee that no CLU proc can define the same symbol,
//! because the lexer lowercases every identifier. The array and sequence constructors' appends
//! have no CLU name, and use `CLU_RT_array_constructor_addh` and
//! `CLU_RT_sequence_constructor_addh`.
//!
//! ## Calling convention
//!
//! A runtime function uses the same convention as a compiled CLU routine, described in
//! `cluck_internals/exceptions.md`. Its first argument is the caller's outcome buffer, an array of
//! 8-byte slots, and it returns a status:
//!
//! ```c
//! typedef union clu_slot { int64_t i; double r; uint8_t b; void *p; } clu_slot;
//!
//! /* 0: returned normally, and result k is in slot k.
//!    1: signalled failure, and slot 0 holds the message string.
//!    2..: signalled the declared exception at that index in name order, with
//!         its values in slots 0.. */
//! uint32_t CLU_RT_<type>_<operation>(clu_slot *out, <arguments>);
//! ```
//!
//! Iterators take `clu_body body, void *env` after `out`. Each item goes to `body(env, values)`
//! in the same slot layout as procedure results. Only failure writes to `out`.
//!
//! A result or signal value is written at the start of its slot: `int` as an `int64_t`, `real`
//! a `double`, `bool`, `null` and `char` a `uint8_t`, and `string`, `array[t]`, `sequence[t]`,
//! `record[...]`, `struct[...]`, `file_name`, `date`, `stream` and `istream` a pointer.
//! A runtime function returns its declared signals as statuses starting at 2 in name order,
//! matching compiled CLU. An allocation failure signals `failure("out of memory")`, and an array or
//! sequence operation that would make `Low`, `High` or `Size` an illegal int signals
//! `failure("low bound overflow")`, `failure("high bound overflow")` or `failure("size overflow")`,
//! and leaves the array unchanged.
//!
//! ## Value encoding
//!
//! An argument is passed as the LLVM type of its CLU type: `int` is an `int64_t`, `real` a
//! `double`, `bool` and `null` an `i1`, `char` a `uint8_t`, and `string`, `array[t]`,
//! `sequence[t]`, `file_name`, `date`, `stream` and `istream` a pointer. One runtime function serves
//! every instance of a parameterised type, so an argument of type `t` is a 64-bit word instead.
//! Operations that need to know how big `t` is take `elem_size` after their own arguments.
//! `elem_size` is the number of low-order bytes of the word that hold the value:
//!
//! | CLU type        | `elem_size` | word                                |
//! |-----------------|-------------|-------------------------------------|
//! | `int`           | 8           | the value                           |
//! | `real`          | 8           | the IEEE 754 binary64 bits          |
//! | `bool`          | 1           | zero-extended 0 or 1                |
//! | `char`          | 1           | the zero-extended byte              |
//! | `null`          | 1           | zero-extended, and carries no value |
//! | `string`        | 8           | the pointer, as an integer          |
//! | `array[T]`      | 8           | the pointer, as an integer          |
//! | `sequence[T]`   | 8           | the pointer, as an integer          |
//! | `record[...]`   | 8           | the pointer, as an integer          |
//! | `struct[...]`   | 8           | the pointer, as an integer          |
//! | `date`          | 8           | the pointer, as an integer          |
//! | `file_name`     | 8           | the pointer, as an integer          |
//! | `istream`       | 8           | the pointer, as an integer          |
//! | `stream`        | 8           | the pointer, as an integer          |
//! | `any`           | 8           | the box pointer, as an integer      |
//!
//! A result of type `t` is written at the start of its slot as `t` itself, like any other result,
//! not as a word: a one-byte element is a `uint8_t`, and an eight-byte element is all eight bytes.
//!
//! ## String layout
//!
//! A `string` points to its size as an `int64_t`, followed by exactly that many bytes, with no
//! terminator. A string may contain NUL bytes. Code generation emits string literals in this
//! layout, and libcluck allocates strings in it.
//!
//! ```c
//! struct clu_string { int64_t size; uint8_t bytes[]; };
//! ```
//!
//! ## Record and struct layout
//!
//! A `record[...]` or `struct[...]` points to an array of `field_count` 8-byte `clu_slot`s in
//! canonical lexicographic field-name order, using the same value encoding as the outcome buffer.
//! The runtime allocates scanned memory (`GC_MALLOC`) when any field can hold a pointer and
//! zero-initialized pointer-free memory (`GC_MALLOC_ATOMIC`) when every field is scalar.
//!
//! A `oneof` or `variant` uses the record allocator for two slots. The first holds the
//! zero-based tag index in lexicographic order. The second holds the active payload encoded
//! as an array element word. Any possible pointer payload requires scanned storage.
//!
//! ## Runtime functions
//!
//! Each one's result, if it has one, goes in slot 0.
//!
//! ```c
//! #include <stdint.h>
//!
//! /* array$create: a new array with the given low bound and no elements. array$new is
//!    array$create(1). */
//! uint32_t CLU_RT_array_create(clu_slot *out, int64_t low, int64_t elem_size);
//! uint32_t CLU_RT_array_new(clu_slot *out, int64_t elem_size);
//!
//! /* array$predict: array$create(low). A nonzero size hints at how many addh's (positive) or
//!    addl's (negative) will follow, and may reserve room for some of them. */
//! uint32_t CLU_RT_array_predict(clu_slot *out, int64_t low, int64_t size, int64_t elem_size);
//!
//! /* array$fill: a new array with the given low bound, holding size copies of element. */
//! uint32_t CLU_RT_array_fill(clu_slot *out, int64_t low, int64_t size, uint64_t element,
//!                            int64_t elem_size);
//!
//! /* The array constructor's append: appends element after the array's last element, and
//!    gives back array. */
//! uint32_t CLU_RT_array_constructor_addh(clu_slot *out, void *array, uint64_t element);
//!
//! /* High is low + size - 1, including when the array is empty. */
//! uint32_t CLU_RT_array_low(clu_slot *out, const void *array);
//! uint32_t CLU_RT_array_high(clu_slot *out, const void *array);
//! uint32_t CLU_RT_array_size(clu_slot *out, const void *array);
//! uint32_t CLU_RT_array_empty(clu_slot *out, const void *array);
//!
//! /* array$fetch gives the element at index, and array$store replaces it with element.
//!    array$bottom and array$top give the elements at the low and high bounds. */
//! uint32_t CLU_RT_array_fetch(clu_slot *out, void *array, int64_t index);
//! uint32_t CLU_RT_array_store(clu_slot *out, void *array, int64_t index, uint64_t element);
//! uint32_t CLU_RT_array_bottom(clu_slot *out, void *array);
//! uint32_t CLU_RT_array_top(clu_slot *out, void *array);
//!
//! /* array$addh and array$addl add element after the last element or before the first, and
//!    addl lowers the low bound by one. array$remh and array$reml remove and give back the last
//!    or first element, and reml raises the low bound by one. array$set_low changes the low
//!    bound, and array$trim keeps at most size elements, starting at index low, which becomes
//!    the low bound. */
//! uint32_t CLU_RT_array_addh(clu_slot *out, void *array, uint64_t element);
//! uint32_t CLU_RT_array_addl(clu_slot *out, void *array, uint64_t element);
//! uint32_t CLU_RT_array_remh(clu_slot *out, void *array);
//! uint32_t CLU_RT_array_reml(clu_slot *out, void *array);
//! uint32_t CLU_RT_array_set_low(clu_slot *out, void *array, int64_t low);
//! uint32_t CLU_RT_array_trim(clu_slot *out, void *array, int64_t low, int64_t size);
//!
//! /* sequence$new: an empty sequence. A sequence has an array's layout, with a low bound of 1.
//!    The sequence constructor's append adds element after the last element in place, and gives
//!    back sequence, which only the constructor can see yet. sequence$fill gives size copies of
//!    element, and sequence$e2s a sequence of just element. */
//! uint32_t CLU_RT_sequence_new(clu_slot *out, int64_t elem_size);
//! uint32_t CLU_RT_sequence_constructor_addh(clu_slot *out, void *sequence, uint64_t element);
//! uint32_t CLU_RT_sequence_fill(clu_slot *out, int64_t size, uint64_t element,
//!                               int64_t elem_size);
//! uint32_t CLU_RT_sequence_e2s(clu_slot *out, uint64_t element, int64_t elem_size);
//!
//! /* sequence$fetch gives the element at index, and sequence$bottom and top the first and last. */
//! uint32_t CLU_RT_sequence_size(clu_slot *out, const void *sequence);
//! uint32_t CLU_RT_sequence_empty(clu_slot *out, const void *sequence);
//! uint32_t CLU_RT_sequence_fetch(clu_slot *out, const void *sequence, int64_t index);
//! uint32_t CLU_RT_sequence_bottom(clu_slot *out, const void *sequence);
//! uint32_t CLU_RT_sequence_top(clu_slot *out, const void *sequence);
//!
//! /* Each of these gives a new sequence and leaves its arguments unchanged. replace gives
//!    sequence with element at index. addh and addl add element after the last element or
//!    before the first, and remh and reml leave out the last or first. subseq gives at most count
//!    elements, starting at index, which may be one past the last. a2s gives a sequence of the
//!    array's elements, and s2a a new array with low bound 1. */
//! uint32_t CLU_RT_sequence_replace(clu_slot *out, const void *sequence, int64_t index,
//!                                  uint64_t element);
//! uint32_t CLU_RT_sequence_addh(clu_slot *out, const void *sequence, uint64_t element);
//! uint32_t CLU_RT_sequence_addl(clu_slot *out, const void *sequence, uint64_t element);
//! uint32_t CLU_RT_sequence_remh(clu_slot *out, const void *sequence);
//! uint32_t CLU_RT_sequence_reml(clu_slot *out, const void *sequence);
//! uint32_t CLU_RT_sequence_concat(clu_slot *out, const void *first, const void *second);
//! uint32_t CLU_RT_sequence_subseq(clu_slot *out, const void *sequence, int64_t index,
//!                                 int64_t count);
//! uint32_t CLU_RT_sequence_a2s(clu_slot *out, const void *array);
//! uint32_t CLU_RT_sequence_s2a(clu_slot *out, const void *sequence);
//!
//! /* int$parse and int$unparse. */
//! uint32_t CLU_RT_int_parse(clu_slot *out, const void *string);
//! uint32_t CLU_RT_int_unparse(clu_slot *out, int64_t value);
//!
//! /* real$parse and real$unparse. */
//! uint32_t CLU_RT_real_parse(clu_slot *out, const void *string);
//! uint32_t CLU_RT_real_unparse(clu_slot *out, double value);
//!
//! /* real$exponent gives the power of ten of value's first significant digit. real$mantissa
//!    gives value divided by that power of ten, rounded once, or 0.0 for zero. */
//! uint32_t CLU_RT_real_exponent(clu_slot *out, double value);
//! uint32_t CLU_RT_real_mantissa(clu_slot *out, double value);
//!
//! /* string$s2ac gives a new array[char]; string$ac2s takes one. */
//! uint32_t CLU_RT_string_s2ac(clu_slot *out, const void *string);
//! uint32_t CLU_RT_string_ac2s(clu_slot *out, const void *array);
//!
//! /* string$s2sc gives a new sequence[char]; string$sc2s takes one. */
//! uint32_t CLU_RT_string_s2sc(clu_slot *out, const void *string);
//! uint32_t CLU_RT_string_sc2s(clu_slot *out, const void *sequence);
//!
//! /* String operations, which count bytes. string$fetch gives the byte at a
//!    1-based index. string$indexc and string$indexs give the least 1-based index at which c or
//!    pattern occurs in string, or 0, and an empty pattern is at index 1. string$lt, le, ge and
//!    gt compare bytes as unsigned values, so a proper prefix comes first. string$equal also
//!    serves string$similar, and string$copy gives back its argument. string$c2s, concat, append,
//!    rest, and substr construct new strings. */
//! uint32_t CLU_RT_string_size(clu_slot *out, const void *string);
//! uint32_t CLU_RT_string_empty(clu_slot *out, const void *string);
//! uint32_t CLU_RT_string_fetch(clu_slot *out, const void *string, int64_t index);
//! uint32_t CLU_RT_string_indexc(clu_slot *out, uint8_t c, const void *string);
//! uint32_t CLU_RT_string_indexs(clu_slot *out, const void *pattern, const void *string);
//! uint32_t CLU_RT_string_lt(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_le(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_ge(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_gt(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_equal(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_copy(clu_slot *out, const void *string);
//! uint32_t CLU_RT_string_c2s(clu_slot *out, uint8_t c);
//! uint32_t CLU_RT_string_concat(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_string_append(clu_slot *out, const void *string, uint8_t c);
//! uint32_t CLU_RT_string_rest(clu_slot *out, const void *string, int64_t index);
//! uint32_t CLU_RT_string_substr(clu_slot *out, const void *string, int64_t index, int64_t count);
//!
//! /* Record and struct constructor allocation: `field_count` zero-initialized 8-byte slots,
//!    allocated scanned when `pointer_free` is 0 and pointer-free when `pointer_free` is 1. */
//! uint32_t CLU_RT_record_constructor_new(clu_slot *out, int64_t field_count, uint8_t pointer_free);
//! uint32_t CLU_RT_struct_constructor_new(clu_slot *out, int64_t field_count, uint8_t pointer_free);
//!
//! /* box_any gives an any for a word whose type has the given descriptor, or the word itself when
//!    that type is any. force gives the value in an any, at the width of the target type, or
//!    signals wrong_type if it has another type. runtime/src/any.h declares both. */
//! uint32_t CLU_RT_box_any(clu_slot *out, const TypeDescriptor *type, uint64_t word);
//! uint32_t CLU_RT_force(clu_slot *out, const TypeDescriptor *target, uint64_t any);
//!
//! uint32_t CLU_RT_file_name_create(clu_slot *out, const void *dir, const void *name,
//!                                  const void *suffix, const void *other);
//! uint32_t CLU_RT_file_name_parse(clu_slot *out, const void *path);
//! uint32_t CLU_RT_file_name_unparse(clu_slot *out, const void *file);
//! uint32_t CLU_RT_file_name_get_dir(clu_slot *out, const void *file);
//! uint32_t CLU_RT_file_name_get_name(clu_slot *out, const void *file);
//! uint32_t CLU_RT_file_name_get_suffix(clu_slot *out, const void *file);
//! uint32_t CLU_RT_file_name_get_other(clu_slot *out, const void *file);
//! uint32_t CLU_RT_file_name_make_output(clu_slot *out, const void *file, const void *suffix);
//! uint32_t CLU_RT_file_name_make_temp(clu_slot *out, const void *dir, const void *program,
//!                                     const void *id);
//! uint32_t CLU_RT_file_name_equal(clu_slot *out, const void *a, const void *b);
//! uint32_t CLU_RT_file_name_copy(clu_slot *out, const void *file);
//!
//! uint32_t CLU_RT_working_dir(clu_slot *out);
//! uint32_t CLU_RT_set_working_dir(clu_slot *out, const void *directory);
//! uint32_t CLU_RT_delete_file(clu_slot *out, const void *file);
//! uint32_t CLU_RT_rename_file(clu_slot *out, const void *from, const void *to);
//! uint32_t CLU_RT_user_name(clu_slot *out);
//!
//! uint32_t CLU_RT_e_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
//! uint32_t CLU_RT_f_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
//! uint32_t CLU_RT_g_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
//!
//! /* Dates are immutable pointers. get_all writes six int slots in day, month, year,
//!    hour, minute, second order. get_all_with_tz adds a seventh string slot.
//!    get_all_with_fold also writes an eighth int slot for the occurrence.
//!    The runtime procedures now and now_utc use the same ABI as date operations.
//!    See runtime/src/date.h for their signatures. */
//! uint32_t CLU_RT_stream_get_date(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_set_date(clu_slot *out, void *stream, const void *date);
//!
//! /* Streams wrap C stdio files or strings. primary_input, primary_output and error_output each
//!    give the same stream every time. Operations that signal not_possible do so on a closed
//!    stream or one opened for the other direction. reset also does on an append-only stream.
//!    can_read, can_write and is_terminal give false on a closed stream.
//!
//!    create_input supplies a final newline when a nonempty string lacks one. create_output
//!    collects bytes in a private buffer. get_contents returns a copy of those bytes and signals
//!    not_possible for any other stream. reset rewinds string input and clears string output.
//!
//!    getl consumes the newline. gets and getbuf leave the terminator. On a buffered terminal,
//!    getbuf reads new input as one editable unit. getc_image drains pending input before a
//!    direct, unechoed terminal read. putc_image writes a byte without adding it to the unfinished
//!    line or ending that line.
//!    Terminal input flushes output on the same device. An unfinished line replaces the prompt.
//!    Other streams have no prompt, report false for both buffering modes and signal
//!    not_possible on an attempt to change them. empty is true when no characters remain.
//!
//!    putzero, putleft, putright and putspace signal negative_field_width before looking at the
//!    stream. get_lineno counts newlines since open or reset, except those getc_image reads.
//!    set_lineno is ignored because neither POSIX files nor strings store line numbers.
//!    get_line_length and get_page_length give a terminal's width and height, and signal no_limit
//!    for other streams.
//!
//!    flush never signals. close signals failure if output was lost, including in an earlier
//!    flush, and CLU_RT_finish reports lost output in the streams that are still open. */
//! uint32_t CLU_RT_stream_open(clu_slot *out, const void *name, const void *mode);
//! uint32_t CLU_RT_stream_get_name(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_create_input(clu_slot *out, const void *string);
//! uint32_t CLU_RT_stream_create_output(clu_slot *out);
//! uint32_t CLU_RT_stream_get_contents(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_primary_input(clu_slot *out);
//! uint32_t CLU_RT_stream_primary_output(clu_slot *out);
//! uint32_t CLU_RT_stream_error_output(clu_slot *out);
//! uint32_t CLU_RT_stream_can_read(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_can_write(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_is_closed(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_is_terminal(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_getc(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_getc_image(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_peekc(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_empty(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_getl(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_gets(clu_slot *out, void *stream, const void *terminators);
//! uint32_t CLU_RT_stream_getbuf(clu_slot *out, void *stream, const void *terminators);
//! uint32_t CLU_RT_stream_get_prompt(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_set_prompt(clu_slot *out, void *stream, const void *prompt);
//! uint32_t CLU_RT_stream_get_input_buffered(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_get_output_buffered(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_set_input_buffered(clu_slot *out, void *stream, bool buffered);
//! uint32_t CLU_RT_stream_set_output_buffered(clu_slot *out, void *stream, bool buffered);
//! uint32_t CLU_RT_stream_putc(clu_slot *out, void *stream, uint8_t c);
//! uint32_t CLU_RT_stream_putc_image(clu_slot *out, void *stream, uint8_t c);
//! uint32_t CLU_RT_stream_puts(clu_slot *out, void *stream, const void *string);
//! uint32_t CLU_RT_stream_putl(clu_slot *out, void *stream, const void *string);
//! uint32_t CLU_RT_stream_putzero(clu_slot *out, void *stream, const void *string, int64_t width);
//! uint32_t CLU_RT_stream_putleft(clu_slot *out, void *stream, const void *string, int64_t width);
//! uint32_t CLU_RT_stream_putright(clu_slot *out, void *stream, const void *string,
//!                                 int64_t width);
//! uint32_t CLU_RT_stream_putspace(clu_slot *out, void *stream, int64_t width);
//! uint32_t CLU_RT_stream_get_lineno(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_set_lineno(clu_slot *out, const void *stream, int64_t line);
//! uint32_t CLU_RT_stream_get_line_length(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_get_page_length(clu_slot *out, const void *stream);
//! uint32_t CLU_RT_stream_reset(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_flush(clu_slot *out, void *stream);
//! uint32_t CLU_RT_stream_close(clu_slot *out, void *stream);
//! ```
//!
//! `CLU_RT_array_constructor_addh` must give back the same pointer it was given. Arrays are
//! mutable objects with identity, so growing or shrinking an array must not change its address; a
//! header that points to separately allocated element storage satisfies this.
//!
//! ## Memory
//!
//! CLU has no way to free an object, so every string, array, record and struct that libcluck
//! returns comes from
//! its garbage collector. The `main` that code generation emits calls `void CLU_RT_init_v1(void)`
//! before `start_up`, so the collector is running before anything is allocated. The collector
//! finds pointers on the stack, in registers and in global data. String literals are constants
//! outside the collected heap, which the collector ignores. The outcome buffers that calls share
//! are on the stack, so a string or array in a slot stays alive.
//!
//! ## Program exit and call sites
//!
//! `main` passes `start_up`'s outcome to libcluck, and returns what it gets back as the exit
//! status:
//!
//! ```c
//! /* start_up returned normally. Flushes stdout, and returns status, or 1 if the flush failed. */
//! int32_t CLU_RT_finish(int32_t status);
//!
//! /* start_up signalled failure. Flushes stdout, prints "failure: <message>" on stderr and
//!    returns 1. */
//! int32_t CLU_RT_uncaught_failure(const void *message);
//!
//! /* A callee returned a status it can't signal. Prints it on stderr and aborts. */
//! void CLU_RT_bad_status(uint32_t status);
//! ```
//!
//! Every call to a compiled CLU routine or a runtime function calls `CLU_RT_bad_status` for a
//! status other than normal return or `failure`.
//!
//! `CLU_RT_array_copy1(clu_slot *out, const void *array)` returns a shallow copy.
//! The word entries `CLU_RT_collection_compare`, `CLU_RT_collection_copy`,
//! `CLU_RT_array_fill_copy` and `CLU_RT_sequence_fill_copy` take the element descriptor
//! in actual 0 and its comparison or copy routine in operation slot 0.
//!
//! `CLU_RT_image_encode` and `CLU_RT_image_decode` use the same word entries for all six type
//! generators. Array and sequence instances supply the element operation in slot 0. Records,
//! structs, oneofs and variants supply one operation per field or tag in canonical order.
//! The file format and limits are in `cluck_internals/image-streams.md`.
//!
//! ## Operations as routine values
//!
//! Each routine value points to a canonical `{entry, inst}` record. The entry takes
//! `out` (and for iterators, `body` and `env`), then `inst` and one word per argument.
//! A primitive operation such as `int$lt` has a static record and a null instance.
//! For constructed types, libcluck interns the operation with its owner instance,
//! selector or element descriptor, and the routines for its components. A field
//! comparison takes two words and returns a bool. A copy takes one word and returns
//! the component type. Both need one outcome slot for the result or failure.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use super::sem_tree::{ExceptionSpec, RoutineType, TypeSpec};
use crate::parser::ast;

mod aggregates;
mod collections;
mod dates;
mod file_names;
mod primitives;
mod routines;
mod streams;
mod strings;

use aggregates::SELECTOR_OPS;
pub use aggregates::{
    ONEOF_NEW, RECORD_CONSTRUCTOR_NEW, RECORD_GET, RECORD_SET, STRUCT_CONSTRUCTOR_NEW, STRUCT_GET,
    STRUCT_REPLACE, VARIANT_NEW,
};
pub use collections::{
    ARRAY_CREATE, CONSTRUCTOR_ADDH, CONSTRUCTOR_FILL, SEQUENCE_CONSTRUCTOR_ADDH, SEQUENCE_NEW,
};
pub(super) use dates::CLOCKS;

/// The built-in types that operations belong to. A parameterised type has one entry for every
/// parameter, so `array[int]` and `array[bool]` share `Array`'s operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinType {
    Null,
    Bool,
    Int,
    Real,
    Char,
    String,
    Array,
    Sequence,
    Record,
    Oneof,
    Variant,
    Struct,
    Procedure,
    Iterator,
    Date,
    FileName,
    Stream,
    Istream,
}

impl BuiltinType {
    /// The built-in type whose operations `typ` has, or `None` for a cluster's type, whose
    /// operations are its own routines, and for `any`, which has none (Appendix II.14).
    pub fn of(typ: &TypeSpec) -> Option<BuiltinType> {
        Some(match typ {
            TypeSpec::Null => BuiltinType::Null,
            TypeSpec::Bool => BuiltinType::Bool,
            TypeSpec::Int => BuiltinType::Int,
            TypeSpec::Real => BuiltinType::Real,
            TypeSpec::Char => BuiltinType::Char,
            TypeSpec::String => BuiltinType::String,
            TypeSpec::Array(_) => BuiltinType::Array,
            TypeSpec::Sequence(_) => BuiltinType::Sequence,
            TypeSpec::Record(_) => BuiltinType::Record,
            TypeSpec::Oneof(_) => BuiltinType::Oneof,
            TypeSpec::Variant(_) => BuiltinType::Variant,
            TypeSpec::Struct(_) => BuiltinType::Struct,
            TypeSpec::Procedure(_) => BuiltinType::Procedure,
            TypeSpec::Iterator(_) => BuiltinType::Iterator,
            TypeSpec::Date => BuiltinType::Date,
            TypeSpec::FileName => BuiltinType::FileName,
            TypeSpec::Stream => BuiltinType::Stream,
            TypeSpec::Istream => BuiltinType::Istream,
            TypeSpec::Any | TypeSpec::Cluster(_) | TypeSpec::Parameter(_) => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            BuiltinType::Null => "null",
            BuiltinType::Bool => "bool",
            BuiltinType::Int => "int",
            BuiltinType::Real => "real",
            BuiltinType::Char => "char",
            BuiltinType::String => "string",
            BuiltinType::Array => "array",
            BuiltinType::Sequence => "sequence",
            BuiltinType::Record => "record",
            BuiltinType::Oneof => "oneof",
            BuiltinType::Variant => "variant",
            BuiltinType::Struct => "struct",
            BuiltinType::Procedure => "proctype",
            BuiltinType::Iterator => "itertype",
            BuiltinType::Date => "date",
            BuiltinType::FileName => "file_name",
            BuiltinType::Stream => "stream",
            BuiltinType::Istream => "istream",
        }
    }
}

/// A type in an operation's signature, before the owner's parameters are substituted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpType {
    Null,
    Bool,
    Int,
    Real,
    Char,
    String,
    Date,
    FileName,
    Istream,
    /// `array[char]`, whatever type the operation belongs to.
    CharArray,
    /// `sequence[char]`, whatever type the operation belongs to.
    CharSequence,
    /// `array[t]`, for the element type `t` of a `sequence[t]` operation.
    ElemArray,
    /// The type the operation belongs to, such as `array[t]` for `array$create`.
    Owner,
    /// The element type `t` of an `array[t]` or `sequence[t]` operation.
    Elem,
    /// The type of the selected field or tag.
    Component,
    /// The `record[...]` with the same fields as the `struct[...]` the operation belongs to.
    OwnerRecord,
    /// The `oneof[...]` with the same tags and payload types as the owning `variant[...]`.
    OwnerOneof,
    /// The `variant[...]` with the same tags and payload types as the owning `oneof[...]`.
    OwnerVariant,
}

/// One built-in operation, as the reference manual's Appendix II defines it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Operation {
    pub owner: BuiltinType,
    pub name: &'static str,
    pub args: &'static [OpType],
    pub returns: &'static [OpType],
    /// The signals the manual lists. Every operation can also signal `failure`, so it isn't listed.
    pub signals: &'static [&'static str],
    pub implementation: Implementation,
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}${}", self.owner.name(), self.name)
    }
}

impl fmt::Debug for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Implementation {
    /// Code generation emits the operation as inline LLVM code.
    Inline(InlineOp),
    /// Code generation calls a function in libcluck.
    Runtime(RuntimeFn),
    /// A shared libcluck entry that calls each component type's required operation.
    Collection {
        symbol: &'static str,
        required: &'static str,
    },
    /// The runtime calls the loop body with the types in `returns` on each yield.
    Iterator(&'static str),
    /// Code generation emits a private function specialized to the owner's fields or tags.
    Helper(HelperOp),
}

/// The operations that code generation emits inline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineOp {
    Null(NullOp),
    Bool(BoolOp),
    Int(IntOp),
    Real(RealOp),
    Char(CharOp),
    Component(ComponentOp),
    Union(UnionOp),
    ReturnArgument,
    /// Compare the addresses of two objects.
    Identity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnionOp {
    Make,
    Is,
    Value,
    Change,
    Assign,
}

/// Operations on a single selected component of a `record` or `struct`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentOp {
    Get,
    Set,
}

/// Operations on records, structs and tagged unions emitted as helper functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperOp {
    /// Compare fields in canonical order or, for matching tags, compare the active payload
    /// using the named operation.
    Compare(&'static str),
    /// A new object of the result type with the same fields or tag and payload.
    ShallowCopy,
    /// A new object holding each component's type's `copy` of that component.
    Copy,
    /// A new struct, with the selected component replaced.
    Replace,
}

impl HelperOp {
    /// The operation every component's type must have, from the manual's `where` clause.
    pub fn component_op(self) -> Option<&'static str> {
        match self {
            HelperOp::Compare(name) => Some(name),
            HelperOp::Copy => Some("copy"),
            HelperOp::ShallowCopy | HelperOp::Replace => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NullOp {
    Equal,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOp {
    And,
    Or,
    Not,
    Equal,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntOp {
    Add,
    Sub,
    Mul,
    Minus,
    Abs,
    Div,
    Mod,
    Power,
    Lt,
    Le,
    Ge,
    Gt,
    Equal,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealOp {
    Add,
    Sub,
    Mul,
    Minus,
    Abs,
    Div,
    Power,
    I2r,
    R2i,
    Trunc,
    Lt,
    Le,
    Ge,
    Gt,
    Equal,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharOp {
    I2c,
    C2i,
    Lt,
    Le,
    Ge,
    Gt,
    Equal,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeFn {
    pub symbol: &'static str,
    /// Whether the size of `t` is passed after the operation's own arguments.
    pub elem_size: bool,
}

const OWNER: &[OpType] = &[OpType::Owner];
const OWNERS: &[OpType] = &[OpType::Owner, OpType::Owner];
const ELEM: &[OpType] = &[OpType::Elem];
const BOOL: &[OpType] = &[OpType::Bool];
const INT: &[OpType] = &[OpType::Int];
const INTS: &[OpType] = &[OpType::Int, OpType::Int];
const CHAR: &[OpType] = &[OpType::Char];
const STRING: &[OpType] = &[OpType::String];
const BOUNDS: &[&str] = &["bounds"];

const fn runtime_op(
    owner: BuiltinType,
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    Operation {
        owner,
        name,
        args,
        returns,
        signals,
        implementation: Implementation::Runtime(RuntimeFn {
            symbol,
            elem_size: false,
        }),
    }
}

/// equal and similar compare identity, and copy gives back its argument.
const fn identity_ops(owner: BuiltinType) -> [Operation; 3] {
    [
        Operation {
            owner,
            name: "equal",
            args: OWNERS,
            returns: BOOL,
            signals: &[],
            implementation: Implementation::Inline(InlineOp::Identity),
        },
        Operation {
            owner,
            name: "similar",
            args: OWNERS,
            returns: BOOL,
            signals: &[],
            implementation: Implementation::Inline(InlineOp::Identity),
        },
        Operation {
            owner,
            name: "copy",
            args: OWNER,
            returns: OWNER,
            signals: &[],
            implementation: Implementation::Inline(InlineOp::ReturnArgument),
        },
    ]
}

fn is_selector_op(op: &'static Operation) -> bool {
    SELECTOR_OPS
        .iter()
        .any(|&selector| std::ptr::eq(selector, op))
}

/// The operations that a CLU program can name as `T$op`.
fn table() -> impl Iterator<Item = &'static Operation> {
    std::iter::once(&ARRAY_CREATE)
        .chain(routines::ITERATORS)
        .chain(collections::ARRAY_CREATION_OPS)
        .chain(collections::ARRAY_ACCESS_OPS)
        .chain(collections::ARRAY_RESIZE_OPS)
        .chain(primitives::NULL_OPS)
        .chain(primitives::BOOL_OPS)
        .chain(primitives::INT_OPS)
        .chain(primitives::REAL_OPS)
        .chain(primitives::CHAR_OPS)
        .chain(primitives::CONVERSION_OPS)
        .chain(strings::STRING_OPS)
        .chain(routines::PROCEDURE_OPS)
        .chain(routines::ITERATOR_TYPE_OPS)
        .chain(dates::DATE_OPS)
        .chain(file_names::FILE_NAME_OPS)
        .chain(streams::STREAM_IDENTITY_OPS)
        .chain(streams::STREAM_OPS)
        .chain(streams::ISTREAM_IDENTITY_OPS)
        .chain(streams::ISTREAM_OPS)
        .chain(streams::IMAGE_OPS.iter().flatten())
        .chain(std::iter::once(&SEQUENCE_NEW))
        .chain(collections::SEQUENCE_OPS)
        .chain(aggregates::RECORD_OPS)
        .chain(aggregates::STRUCT_OPS)
        .chain(aggregates::UNION_OPS)
}

/// An operation applied to a specific owner type, with that type's parameters substituted into
/// its signature.
#[derive(Clone)]
pub struct ResolvedOp {
    pub(crate) operations: Option<Arc<super::requirements::Operations>>,
    op: &'static Operation,
    owner: TypeSpec,
    /// Canonical field index in `owner`'s `Fields` for selector-parameterized operations such as
    /// `record$get_<name>`, `struct$get_<name>`, `record$set_<name>` and `struct$replace_<name>`.
    selector: Option<usize>,
    args: Vec<TypeSpec>,
    returns: Vec<TypeSpec>,
}

impl ResolvedOp {
    /// Apply `op` to `owner`, or return `None` if `op` doesn't belong to that type, requires a
    /// field selector, or needs an operation that one of the owner's components lacks.
    pub fn new(op: &'static Operation, owner: TypeSpec) -> Option<ResolvedOp> {
        Self::signature(op, owner).filter(|o| satisfies_where_clause(op, &o.owner, false))
    }

    fn signature(op: &'static Operation, owner: TypeSpec) -> Option<Self> {
        if is_selector_op(op)
            || matches!(
                op.implementation,
                Implementation::Inline(
                    InlineOp::Component(_)
                        | InlineOp::Union(
                            UnionOp::Make | UnionOp::Is | UnionOp::Value | UnionOp::Change
                        )
                ) | Implementation::Helper(HelperOp::Replace)
            )
            || BuiltinType::of(&owner) != Some(op.owner)
        {
            return None;
        }
        let substitute = |types: &[OpType]| -> Option<Vec<TypeSpec>> {
            types
                .iter()
                .map(|typ| substitute(*typ, &owner, None))
                .collect()
        };
        Some(ResolvedOp {
            operations: None,
            op,
            args: substitute(op.args)?,
            returns: substitute(op.returns)?,
            owner,
            selector: None,
        })
    }

    /// Apply a selector-parameterized `op` (such as `RECORD_GET` or `STRUCT_REPLACE`)
    /// to canonical field `selector` of `owner`.
    pub fn selecting(
        op: &'static Operation,
        owner: TypeSpec,
        selector: usize,
    ) -> Option<ResolvedOp> {
        if !is_selector_op(op) || BuiltinType::of(&owner) != Some(op.owner) {
            return None;
        }
        let fields = owner.fields()?;
        let component = &fields.as_slice().get(selector)?.typ;
        let substitute = |types: &[OpType]| -> Option<Vec<TypeSpec>> {
            types
                .iter()
                .map(|typ| substitute(*typ, &owner, Some(component)))
                .collect()
        };
        Some(ResolvedOp {
            operations: None,
            op,
            args: substitute(op.args)?,
            returns: substitute(op.returns)?,
            owner,
            selector: Some(selector),
        })
    }

    pub fn op(&self) -> &'static Operation {
        self.op
    }

    pub fn owner(&self) -> &TypeSpec {
        &self.owner
    }

    /// Canonical field index for selector-parameterized operations, or `None` for fixed ops.
    pub fn selector(&self) -> Option<usize> {
        self.selector
    }

    pub fn args(&self) -> &[TypeSpec] {
        &self.args
    }

    pub fn returns(&self) -> &[TypeSpec] {
        &self.returns
    }

    /// The exceptions this operation declares (not including `failure`), with the types of the
    /// values each carries.
    pub fn signals(&self) -> impl Iterator<Item = (&'static str, &'static [TypeSpec])> + use<> {
        self.op.signals.iter().map(|&name| {
            // Only `not_possible(string)` carries a value among the built-in signals.
            let types: &'static [TypeSpec] = if name == "not_possible" {
                &[TypeSpec::String]
            } else {
                &[]
            };
            (name, types)
        })
    }
}

// A routine's identity does not depend on which subtrees its equates share.
impl PartialEq for ResolvedOp {
    fn eq(&self, other: &Self) -> bool {
        self.op == other.op && self.selector == other.selector && self.owner == other.owner
    }
}

impl ResolvedOp {
    pub fn value_type(&self) -> TypeSpec {
        let signature = self.routine_type().into();
        match self.op.implementation {
            Implementation::Iterator(_) => TypeSpec::Iterator(signature),
            _ => TypeSpec::Procedure(signature),
        }
    }

    /// The operation's type as a routine value, with its signals in name order as the routine
    /// calling convention numbers them.
    pub fn routine_type(&self) -> RoutineType {
        let mut signals: Vec<ExceptionSpec> = self
            .signals()
            .map(|(name, types)| ExceptionSpec {
                name: name.to_owned(),
                types: types.to_vec(),
            })
            .collect();
        signals.sort_by(|a, b| a.name.cmp(&b.name));
        RoutineType {
            args: self.args.clone(),
            results: self.returns.clone(),
            signals,
        }
    }
}

impl fmt::Display for ResolvedOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.op)?;
        if let Some(index) = self.selector
            && let Some(fields) = self.owner.fields()
            && let Some(field) = fields.as_slice().get(index)
        {
            f.write_str(&field.name)?;
        }
        Ok(())
    }
}

// The signature follows from the operation and the owner, so it's left out.
impl fmt::Debug for ResolvedOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct OpName<'a>(&'a ResolvedOp);
        impl fmt::Debug for OpName<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self.0, f)
            }
        }
        let mut d = f.debug_tuple("ResolvedOp");
        d.field(&OpName(self)).field(&self.owner);
        if let Some(ops) = &self.operations {
            d.field(ops);
        }
        d.finish()
    }
}

fn substitute(typ: OpType, owner: &TypeSpec, component: Option<&TypeSpec>) -> Option<TypeSpec> {
    match (typ, owner) {
        (OpType::Null, _) => Some(TypeSpec::Null),
        (OpType::Bool, _) => Some(TypeSpec::Bool),
        (OpType::Int, _) => Some(TypeSpec::Int),
        (OpType::Real, _) => Some(TypeSpec::Real),
        (OpType::Char, _) => Some(TypeSpec::Char),
        (OpType::String, _) => Some(TypeSpec::String),
        (OpType::Date, _) => Some(TypeSpec::Date),
        (OpType::FileName, _) => Some(TypeSpec::FileName),
        (OpType::Istream, _) => Some(TypeSpec::Istream),
        (OpType::CharArray, _) => Some(TypeSpec::Array(Arc::new(TypeSpec::Char))),
        (OpType::CharSequence, _) => Some(TypeSpec::Sequence(Arc::new(TypeSpec::Char))),
        (OpType::Owner, _) => Some(owner.clone()),
        (OpType::Elem, TypeSpec::Array(elem) | TypeSpec::Sequence(elem)) => {
            Some(elem.as_ref().clone())
        }
        (OpType::Elem, _) => None,
        (OpType::ElemArray, TypeSpec::Sequence(elem)) => Some(TypeSpec::Array(Arc::clone(elem))),
        (OpType::ElemArray, _) => None,
        (OpType::Component, _) => component.cloned(),
        (OpType::OwnerRecord, TypeSpec::Struct(fields)) => {
            Some(TypeSpec::Record(Arc::clone(fields)))
        }
        (OpType::OwnerRecord, _) => None,
        (OpType::OwnerOneof, TypeSpec::Variant(fields)) => {
            Some(TypeSpec::Oneof(Arc::clone(fields)))
        }
        (OpType::OwnerOneof, _) => None,
        (OpType::OwnerVariant, TypeSpec::Oneof(fields)) => {
            Some(TypeSpec::Variant(Arc::clone(fields)))
        }
        (OpType::OwnerVariant, _) => None,
    }
}

/// Find the operation `owner$name`.
pub fn lookup(owner: &TypeSpec, name: &str) -> Option<ResolvedOp> {
    let op = signature(owner, name)?;
    satisfies_where_clause(op.op, owner, false).then_some(op)
}

pub(super) fn signature(owner: &TypeSpec, name: &str) -> Option<ResolvedOp> {
    let owner_type = BuiltinType::of(owner)?;
    if let Some(op) = find_in_table(owner_type, name) {
        return ResolvedOp::signature(op, owner.clone());
    }
    let fields = owner.fields()?;
    for &op in SELECTOR_OPS {
        if op.owner != owner_type {
            continue;
        }
        if let Some(field_name) = name.strip_prefix(op.name)
            && !field_name.is_empty()
            && let Some(index) = fields.position(field_name)
        {
            return ResolvedOp::selecting(op, owner.clone(), index);
        }
    }
    None
}

/// Collections with callbacks and the enclosing operations that need them use
/// the same instance and operation table as a first-class routine value.
pub(super) fn requires_dispatch(owner: &TypeSpec, name: &str) -> bool {
    BuiltinType::of(owner)
        .and_then(|typ| find_in_table(typ, name))
        .is_some_and(|op| !satisfies_where_clause(op, owner, true))
}

// Equates can share a field list exponentially often. Visit each node once per requirement.
fn satisfies_where_clause(op: &Operation, owner: &TypeSpec, direct: bool) -> bool {
    let mut visited = HashSet::new();
    let mut worklist = vec![(op, owner)];
    while let Some((op, owner)) = worklist.pop() {
        let Some(required) = required_component_op(op) else {
            continue;
        };
        if direct && matches!(op.implementation, Implementation::Collection { .. }) {
            return false;
        }
        if !visited.insert((owner.shared_node(), required)) {
            continue;
        }
        let mut enqueue = |typ| {
            let op = BuiltinType::of(typ).and_then(|t| find_in_table(t, required))?;
            worklist.push((op, typ));
            Some(())
        };
        match owner {
            TypeSpec::Array(t) | TypeSpec::Sequence(t) => {
                if enqueue(t.as_ref()).is_none() {
                    return false;
                }
            }
            _ => {
                let Some(fields) = owner.fields() else {
                    return false;
                };
                if fields.iter().any(|f| enqueue(&f.typ).is_none()) {
                    return false;
                }
            }
        }
    }
    true
}

pub(super) fn required_component_op(op: &Operation) -> Option<&'static str> {
    match op.implementation {
        Implementation::Helper(helper) => helper.component_op(),
        Implementation::Collection { required, .. } => Some(required),
        Implementation::Inline(_) | Implementation::Runtime(_) | Implementation::Iterator(_) => {
            None
        }
    }
}

fn find_in_table(owner: BuiltinType, name: &str) -> Option<&'static Operation> {
    table().find(|op| op.owner == owner && op.name == name)
}

/// The type operation an infix operator expands to (CLU §10.7).
///
/// Negated comparisons such as `a ~< b` expand to `~(a < b)`, so they resolve the comparison
/// operation and then apply `not` to its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryOpTarget {
    pub name: &'static str,
    pub negated: bool,
}

/// The operation name for a prefix operator (CLU §10.7).
pub fn unary_operation(op: ast::UnaryOp) -> &'static str {
    match op {
        ast::UnaryOp::Negate => "minus",
        ast::UnaryOp::Not => "not",
    }
}

/// The type operation an infix operator expands to (CLU §10.7), or `None` for the short-circuit
/// control-flow operators `cand` and `cor` (CLU §10.8).
pub fn binary_operation(op: ast::BinaryOp) -> Option<BinaryOpTarget> {
    let (name, negated) = match op {
        ast::BinaryOp::Add => ("add", false),
        ast::BinaryOp::Sub => ("sub", false),
        ast::BinaryOp::Concat => ("concat", false),
        ast::BinaryOp::Mul => ("mul", false),
        ast::BinaryOp::Div => ("div", false),
        ast::BinaryOp::Remainder => ("mod", false),
        ast::BinaryOp::Pow => ("power", false),
        ast::BinaryOp::Equals => ("equal", false),
        ast::BinaryOp::NotEquals => ("equal", true),
        ast::BinaryOp::LessThan => ("lt", false),
        ast::BinaryOp::NotLessThan => ("lt", true),
        ast::BinaryOp::LessThanOrEqual => ("le", false),
        ast::BinaryOp::NotLessThanOrEqual => ("le", true),
        ast::BinaryOp::GreaterThan => ("gt", false),
        ast::BinaryOp::NotGreaterThan => ("gt", true),
        ast::BinaryOp::GreaterThanOrEqual => ("ge", false),
        ast::BinaryOp::NotGreaterThanOrEqual => ("ge", true),
        ast::BinaryOp::And => ("and", false),
        ast::BinaryOp::Or => ("or", false),
        ast::BinaryOp::Cand | ast::BinaryOp::Cor => return None,
    };
    Some(BinaryOpTarget { name, negated })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn array(elem: TypeSpec) -> TypeSpec {
        TypeSpec::Array(Arc::new(elem))
    }

    #[test]
    fn lookup_substitutes_the_owners_parameter() {
        let owner = array(array(TypeSpec::Bool));
        let create = lookup(&owner, "create").expect("array$create should exist");

        assert_eq!(create.op(), &ARRAY_CREATE);
        assert_eq!(create.owner(), &owner);
        assert_eq!(create.args(), [TypeSpec::Int]);
        assert_eq!(create.returns(), std::slice::from_ref(&owner));
    }

    #[test]
    fn lookup_needs_both_the_owner_and_the_name_to_match() {
        assert_eq!(lookup(&TypeSpec::Int, "create"), None);
        assert_eq!(lookup(&array(TypeSpec::Int), "make"), None);
        assert_eq!(lookup(&array(TypeSpec::Int), "Create"), None);
    }

    #[test]
    fn lookup_cannot_find_private_array_constructor_operations() {
        assert_eq!(lookup(&array(TypeSpec::Int), CONSTRUCTOR_FILL.name), None);
        assert_eq!(lookup(&array(TypeSpec::Int), CONSTRUCTOR_ADDH.name), None);

        let addh = ResolvedOp::new(&CONSTRUCTOR_ADDH, array(TypeSpec::Char)).unwrap();
        assert_eq!(addh.args(), [array(TypeSpec::Char), TypeSpec::Char]);
        assert_eq!(addh.returns(), [array(TypeSpec::Char)]);
    }

    #[test]
    fn lookup_cannot_find_the_sequence_constructor_append() {
        let sequence = TypeSpec::Sequence(Arc::new(TypeSpec::Char));
        assert_eq!(lookup(&sequence, SEQUENCE_CONSTRUCTOR_ADDH.name), None);

        let addh = ResolvedOp::new(&SEQUENCE_CONSTRUCTOR_ADDH, sequence.clone()).unwrap();
        assert_eq!(addh.args(), [sequence.clone(), TypeSpec::Char]);
        assert_eq!(addh.returns(), std::slice::from_ref(&sequence));
        assert_eq!(ResolvedOp::new(&SEQUENCE_NEW, array(TypeSpec::Char)), None);
    }

    #[test]
    fn lookup_cannot_find_the_constructor_allocators() {
        use crate::semantic::sem_tree::{Field, Fields};

        let fields = Arc::new(
            Fields::new(vec![Field {
                name: "x".to_owned(),
                typ: TypeSpec::Int,
            }])
            .unwrap(),
        );
        let record = TypeSpec::Record(Arc::clone(&fields));
        let structure = TypeSpec::Struct(fields);

        assert_eq!(lookup(&record, RECORD_CONSTRUCTOR_NEW.name), None);
        assert_eq!(lookup(&structure, STRUCT_CONSTRUCTOR_NEW.name), None);

        let rec_new = ResolvedOp::new(&RECORD_CONSTRUCTOR_NEW, record.clone()).unwrap();
        assert_eq!(rec_new.args(), [TypeSpec::Int, TypeSpec::Bool]);
        assert_eq!(rec_new.returns(), std::slice::from_ref(&record));

        let struct_new = ResolvedOp::new(&STRUCT_CONSTRUCTOR_NEW, structure.clone()).unwrap();
        assert_eq!(struct_new.args(), [TypeSpec::Int, TypeSpec::Bool]);
        assert_eq!(struct_new.returns(), std::slice::from_ref(&structure));

        assert_eq!(ResolvedOp::new(&RECORD_CONSTRUCTOR_NEW, structure), None);
        assert_eq!(ResolvedOp::new(&STRUCT_CONSTRUCTOR_NEW, record), None);
    }

    #[test]
    fn an_operation_only_applies_to_its_own_type() {
        assert_eq!(ResolvedOp::new(&ARRAY_CREATE, TypeSpec::Int), None);
        assert_eq!(ResolvedOp::new(&CONSTRUCTOR_ADDH, TypeSpec::String), None);
    }

    #[test]
    fn table_names_are_unique_per_type() {
        let table: Vec<_> = table().collect();
        for (i, op) in table.iter().enumerate() {
            for other in &table[i + 1..] {
                assert!(
                    op.owner != other.owner || op.name != other.name,
                    "{op:?} is in the table twice"
                );
            }
        }
    }

    #[test]
    fn runtime_symbols_cannot_be_spelled_by_a_clu_identifier() {
        for op in table().chain([
            &CONSTRUCTOR_ADDH,
            &CONSTRUCTOR_FILL,
            &RECORD_CONSTRUCTOR_NEW,
            &STRUCT_CONSTRUCTOR_NEW,
        ]) {
            if let Implementation::Runtime(RuntimeFn { symbol, .. })
            | Implementation::Iterator(symbol) = op.implementation
            {
                assert_ne!(
                    symbol,
                    symbol.to_ascii_lowercase(),
                    "{symbol} needs an uppercase letter"
                );
            }
        }
    }

    #[test]
    fn operations_print_as_clu_names() {
        assert_eq!(format!("{ARRAY_CREATE:?}"), "array$create");
    }

    #[test]
    fn lookup_resolves_record_and_struct_selector_ops() {
        use crate::semantic::sem_tree::{Field, Fields};

        let fields = Arc::new(
            Fields::new(vec![
                Field {
                    name: "y".to_owned(),
                    typ: TypeSpec::Bool,
                },
                Field {
                    name: "get_x".to_owned(),
                    typ: TypeSpec::String,
                },
                Field {
                    name: "x".to_owned(),
                    typ: TypeSpec::Int,
                },
            ])
            .unwrap(),
        );
        // Canonical order: 0 = get_x (String), 1 = x (Int), 2 = y (Bool).
        let record = TypeSpec::Record(Arc::clone(&fields));
        let structure = TypeSpec::Struct(fields);

        let rec_get_x = lookup(&record, "get_x").expect("record$get_x should resolve");
        assert_eq!(rec_get_x.op(), &RECORD_GET);
        assert_eq!(rec_get_x.owner(), &record);
        assert_eq!(rec_get_x.selector(), Some(1));
        assert_eq!(rec_get_x.args(), std::slice::from_ref(&record));
        assert_eq!(rec_get_x.returns(), [TypeSpec::Int]);
        assert_eq!(format!("{rec_get_x}"), "record$get_x");

        let rec_get_get_x = lookup(&record, "get_get_x").expect("record$get_get_x should resolve");
        assert_eq!(rec_get_get_x.selector(), Some(0));
        assert_eq!(rec_get_get_x.returns(), [TypeSpec::String]);
        assert_eq!(format!("{rec_get_get_x}"), "record$get_get_x");

        let rec_set_x = lookup(&record, "set_x").expect("record$set_x should resolve");
        assert_eq!(rec_set_x.op(), &RECORD_SET);
        assert_eq!(rec_set_x.owner(), &record);
        assert_eq!(rec_set_x.selector(), Some(1));
        assert_eq!(rec_set_x.args(), [record.clone(), TypeSpec::Int]);
        assert_eq!(rec_set_x.returns(), []);
        assert_eq!(format!("{rec_set_x}"), "record$set_x");

        let rec_set_get_x = lookup(&record, "set_get_x").expect("record$set_get_x should resolve");
        assert_eq!(rec_set_get_x.selector(), Some(0));
        assert_eq!(rec_set_get_x.args(), [record.clone(), TypeSpec::String]);
        assert_eq!(format!("{rec_set_get_x}"), "record$set_get_x");

        let struct_get_y = lookup(&structure, "get_y").expect("struct$get_y should resolve");
        assert_eq!(struct_get_y.op(), &STRUCT_GET);
        assert_eq!(struct_get_y.owner(), &structure);
        assert_eq!(struct_get_y.selector(), Some(2));
        assert_eq!(struct_get_y.args(), std::slice::from_ref(&structure));
        assert_eq!(struct_get_y.returns(), [TypeSpec::Bool]);
        assert_eq!(format!("{struct_get_y}"), "struct$get_y");

        assert_ne!(rec_get_x, rec_get_get_x);
        assert_ne!(rec_get_x, rec_set_x);
        assert_eq!(lookup(&record, "get_"), None);
        assert_eq!(lookup(&record, "get_z"), None);
        assert_eq!(lookup(&record, "get_X"), None);
        assert_eq!(lookup(&record, "set_"), None);
        assert_eq!(lookup(&record, "set_z"), None);
        assert_eq!(lookup(&record, "set_X"), None);
        assert_eq!(lookup(&structure, "set_x"), None);
        assert_eq!(lookup(&TypeSpec::Int, "get_x"), None);
        assert_eq!(lookup(&TypeSpec::Int, "set_x"), None);

        // Selector ops cannot be constructed via `new` or with mismatched owners/indices.
        assert_eq!(ResolvedOp::new(&RECORD_GET, record.clone()), None);
        assert_eq!(ResolvedOp::new(&STRUCT_GET, structure.clone()), None);
        assert_eq!(ResolvedOp::new(&RECORD_SET, record.clone()), None);
        assert_eq!(
            ResolvedOp::selecting(&RECORD_GET, structure.clone(), 0),
            None
        );
        assert_eq!(ResolvedOp::selecting(&STRUCT_GET, record.clone(), 0), None);
        assert_eq!(
            ResolvedOp::selecting(&RECORD_SET, structure.clone(), 0),
            None
        );
        assert_eq!(ResolvedOp::selecting(&RECORD_GET, record.clone(), 3), None);
        assert_eq!(ResolvedOp::selecting(&RECORD_SET, record.clone(), 3), None);
        assert_eq!(
            ResolvedOp::selecting(&ARRAY_CREATE, array(TypeSpec::Int), 0),
            None
        );

        // Even a custom Operation descriptor carrying ComponentOp::Get cannot bypass `selecting`.
        static CUSTOM_COMPONENT_OP: Operation = Operation {
            returns: INT,
            ..RECORD_GET
        };
        assert_eq!(ResolvedOp::new(&CUSTOM_COMPONENT_OP, record.clone()), None);
        assert_eq!(ResolvedOp::selecting(&CUSTOM_COMPONENT_OP, record, 0), None);
    }

    #[test]
    fn custom_union_operations_cannot_bypass_tag_selection() {
        use crate::semantic::sem_tree::{Field, Fields};

        static IS: Operation =
            aggregates::union_op(BuiltinType::Oneof, "is_", OWNER, BOOL, UnionOp::Is);
        let fields = Fields::new(vec![Field {
            name: "x".to_owned(),
            typ: TypeSpec::Int,
        }])
        .unwrap();
        let owner = TypeSpec::Oneof(Arc::new(fields));
        assert_eq!(ResolvedOp::new(&IS, owner), None);
    }

    #[test]
    fn where_clauses_check_shared_field_lists_once() {
        use crate::semantic::sem_tree::{Field, Fields};

        // Each level has two fields of the level below, so the tree has 2^64 leaves.
        let mut record = TypeSpec::Int;
        let mut structure = TypeSpec::Int;
        for _ in 0..64 {
            let pair = |typ: &TypeSpec| {
                Arc::new(
                    Fields::new(vec![
                        Field {
                            name: "a".to_owned(),
                            typ: typ.clone(),
                        },
                        Field {
                            name: "b".to_owned(),
                            typ: typ.clone(),
                        },
                    ])
                    .unwrap(),
                )
            };
            record = TypeSpec::Record(pair(&record));
            structure = TypeSpec::Struct(pair(&structure));
        }
        for name in ["similar", "similar1", "copy"] {
            assert!(lookup(&record, name).is_some(), "record${name}");
        }
        for name in ["equal", "similar", "copy"] {
            assert!(lookup(&structure, name).is_some(), "struct${name}");
        }
    }

    #[test]
    fn selector_prefixes_are_unique_per_type() {
        for (i, &op) in SELECTOR_OPS.iter().enumerate() {
            for &other in &SELECTOR_OPS[i + 1..] {
                assert!(
                    op.owner != other.owner || op.name != other.name,
                    "{op:?} is in SELECTOR_OPS twice"
                );
            }
        }
    }
}
