// C11/C23 6.7.5: _Alignas / alignas is a declaration specifier, not a tag-key
// attribute, so it cannot appear after `struct` or `enum`.
//@ std: c11
//@ expect: compile-fail
struct _Alignas(8) Tag { int x; };
enum _Alignas(8) E { A };
