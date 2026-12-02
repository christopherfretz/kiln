// A name followed by Unicode whitespace (a no-break space, an
// ideographic space; clang treats them as whitespace with
// -Wunicode-whitespace): the written-reference range ends at the name,
// the whitespace is not part of it (spec/ast.md §18.2.1, WP-3866).
//@ std: c++26
//@ written-refs: unicode-whitespace.refs
//@ diag: 12:20 warning "treating Unicode character as whitespace"
//@ diag: 13:18 warning "treating Unicode character as whitespace"
//@ diag: 14:25 warning "treating Unicode character as whitespace"
//@ diag: 15:18 warning "treating Unicode character as whitespace"
template<class T> struct X {};
template<> struct X <int> {};
template struct X　<long>;
template<class T> int vx = 0;
template<> int vx <int> = 1;
