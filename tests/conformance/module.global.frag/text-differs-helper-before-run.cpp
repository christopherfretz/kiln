// [basic.link]/3, spec/modules.md §6 (WP-5893): a header with a `static`
// function in a module's purview and in its importer before the import, with as
// many tokens in both. These are two functions; the importer calls its own.
//@ expect: run
//@ std: c++20
//@ module: td_helper=Inputs/td-helper.cppm
//@ stdout: 10 2
#define TYPE long
#define EXTRA 2
#include "Inputs/td-helper.inc"
import td_helper;
extern "C" int printf(const char *, ...);

int main() { printf("%d %d\n", helper(0), from_module()); }
