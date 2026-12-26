//! String operations.

use super::build_and_run;

#[test]
fn string_queries_count_bytes_and_find_the_first_match() {
    let (stdout, code) = build_and_run(
        "show = proc(out: stream, n: int)
             stream$puts(out, int$unparse(n))
             stream$puts(out, \" \")
         end show

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             nul: string := \"a\\000b\"
             show(out, string$size(nul))
             show(out, char$c2i(string$fetch(nul, 2)))
             show(out, char$c2i(nul[3]))
             show(out, string$size(\"\\303\\251\"))
             show(out, string$indexc('c', \"abcdec\"))
             show(out, string$indexc('z', \"abcde\"))
             show(out, string$indexs(\"de\", \"abcde\"))
             show(out, string$indexs(\"abcde\", \"cd\"))
             show(out, string$indexs(\"\", \"\"))
             if string$empty(\"\") cand ~string$empty(nul) then
                 stream$putl(out, \"empty\")
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "3 0 98 2 3 0 4 0 1 empty\n");
    assert_eq!(code, Some(0));
}

#[test]
fn string_comparisons_order_bytes_as_unsigned_values() {
    let (stdout, code) = build_and_run(
        "show = proc(out: stream, b: bool)
             if b then stream$puts(out, \"T\") else stream$puts(out, \"F\") end
         end show

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             high: string := \"\\377\"
             nul: string := \"a\\000b\"
             show(out, \"a\" < high)
             show(out, high < \"a\")
             show(out, \"ab\" < \"abc\")
             show(out, \"abc\" < \"ab\")
             show(out, nul < \"a\\000c\")
             show(out, \"abc\" <= \"abc\")
             show(out, \"b\" >= \"abc\")
             show(out, \"\\303\\251\" > \"z\")
             show(out, nul = \"a\\000b\")
             show(out, nul = \"a\\000c\")
             show(out, \"a\" ~= \"a\\000\")
             show(out, \"b\" ~< \"a\")
             show(out, string$similar(int$unparse(12), string$copy(\"12\")))
             stream$putl(out, \"\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "TFTFTTTTTFTTT\n");
    assert_eq!(code, Some(0));
}

#[test]
fn string_construction_builds_new_strings() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             equate_s = string$c2s('e') || string$substr(\"hello\", 2, 10)
             out: stream := stream$primary_output()
             a: string := string$c2s('a')
             b: string := string$append(a, 'b')
             c: string := string$concat(b, \"cd\")
             d: string := c || \"ef\"
             stream$putl(out, a)
             stream$putl(out, b)
             stream$putl(out, c)
             stream$putl(out, d)
             stream$putl(out, string$rest(d, 3))
             stream$putl(out, \"[\" || string$rest(d, 7) || \"]\")
             stream$putl(out, \"[\" || string$rest(\"\", 1) || \"]\")
             stream$putl(out, string$substr(d, 2, 3))
             stream$putl(out, string$substr(d, 5, 100))
             stream$putl(out, \"[\" || string$substr(d, 7, 5) || \"]\")
             stream$putl(out, equate_s)
             nul: string := \"x\\000y\" || string$c2s('\\000')
             stream$putl(out, int$unparse(string$size(nul)))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "a\nab\nabcd\nabcdef\ncdef\n[]\n[]\nbcd\nef\n[]\neello\n4\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn strings_convert_to_character_sequences_and_back() {
    let (stdout, code) = build_and_run(
        "split = string$s2sc

         join_with = proc(join: proctype(sequence[char]) returns(string), s: sequence[char]) returns(string)
             return (join(s))
         end join_with

         start_up = proc() returns (int)
             out: stream := stream$primary_output()
             letters: sequence[char] := string$s2sc(\"abc\")
             stream$putl(out, string$sc2s(sequence[char]$addh(letters, 'd')))
             stream$putl(out, join_with(string$sc2s, split(\"xyz\") || letters))

             every_byte: string := \"\"
             code: int := 0
             while code < 256 do
                 every_byte := string$append(every_byte, char$i2c(code))
                 code := code + 1
             end
             bytes: sequence[char] := string$s2sc(every_byte)
             if string$sc2s(bytes) = every_byte cand char$c2i(bytes[256]) = 255 then
                 stream$putl(out, \"same bytes\")
             end
             if sequence[char]$empty(string$s2sc(\"\")) cand string$sc2s(sequence[char]$new()) = \"\" then
                 stream$putl(out, \"empty\")
             end
             return (sequence[char]$size(letters))
         end start_up\n",
    );
    assert_eq!(stdout, "abcd\nxyzabc\nsame bytes\nempty\n");
    assert_eq!(code, Some(3));
}
