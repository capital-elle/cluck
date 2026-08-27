# cluck - CLU Compiler (kinda)

## Introduction

Welcome to cluck -- the **CLU Compiler (kinda)**, a compiler for
the [CLU programing](https://en.wikipedia.org/wiki/CLU_(programming_language)) language, a programming language
developed by Turning Award winner Barbara Liskov in the 1970's at MIT. The language did not see much usage outside 
of MIT, but still introduced a number of key concepts that influenced later languages - including data abstractions,
iterators, generic types, and others.

Although there are limited practical reasons to use the language today, it's role in the history of software makes it
an interesting option to play with to see how language concepts evolved over time. However, there are limited compiler
options that exist - most notably [PCLU](https://github.com/nbuwe/pclu) (which was what we used when I learned CLU at
school)and [clu2c](http://woodsheep.jp/clu2c.html) both of which compile to C first. However they are not maintained,
and can be difficult to get working on your own system. This project is an attempt to make CLU work in a modern compiler
environment by building a LLVM front end for the language.

The name is a backronym -- "CLU Compiler (kinda)" -- and the "(kinda)" is load-bearing: this is meant to be a toy,
for playing around with the language rather than building production worthy software. Although it will have it's own
command line interface, it intends to be as compatible as possible with that of PCLU to be able to be used with
existing CLU projects that may still exist. But at
the end of the day, this project exists to try and let people interested in software engineering history play around
with a lesser known language that still has influence on the languages of today.

The compiler makes use of the LLVM frame work to generate object code for Unix like machines, but does not include 
linking capabilities.  To make use of the compiler, first compile the CLU files to .o's using cluck, and then link them
using gcc or clang.  
