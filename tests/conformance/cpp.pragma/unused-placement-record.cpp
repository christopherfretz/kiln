// [cpp.pragma]/1: '#pragma unused' cannot appear directly in struct, class,
// union, or class template bodies. WP-4162.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ diag: 11:9 error "this pragma cannot appear in struct declaration"
//@ diag: 16:9 error "this pragma cannot appear in class declaration"
//@ diag: 21:9 error "this pragma cannot appear in union declaration"
//@ diag: 27:9 error "this pragma cannot appear in struct declaration"
struct S {
    int x;
#pragma unused(x)
};

class C {
    int x;
#pragma unused(x)
};

union U {
    int x;
#pragma unused(x)
};

template<typename T>
struct TS {
    T x;
#pragma unused(x)
};
