// [cpp.pragma]/1, [class.mem.general]/7: '#pragma clang optimize off/on' and
// '#pragma comment(lib, ...)' inside in-class member bodies, default arguments,
// NSDMIs, nested classes, and class templates take effect eagerly during
// lexing/capture, matching Clang 19/22 IR. WP-4162.
//@ expect: ir
//@ args: -O2 -Xclang -disable-llvm-passes
//@ std: c++20

// 1. optimize off inside f() affects sibling g(), not f().
struct S1 {
    int f() {
#pragma clang optimize off
        return 1;
    }
    int g() {
        return 2;
    }
};
#pragma clang optimize on

// 2. optimize off + on inside f() leaves g() and f()'s lambda optimized.
struct S2 {
    int f() {
#pragma clang optimize off
        auto lam = []() { return 1; };
#pragma clang optimize on
        return lam();
    }
    int g() {
        return 2;
    }
};

// 3. optimize off before class, on inside f(): f() has optnone, g() does not.
#pragma clang optimize off
struct S3 {
    int f() {
        return 1;
#pragma clang optimize on
    }
    int g() {
        return 2;
    }
};

// 4. Nested class: optimize off inside Outer::a() affects Inner::b() and Outer::c().
struct Outer {
    int a() {
#pragma clang optimize off
        return 1;
    }
    struct Inner {
        int b() { return 2; }
    };
    int c() { return 3; }
};
#pragma clang optimize on

// 5. Default argument and NSDMI: optimize off takes effect immediately.
struct SDef {
    int f(int x =
#pragma clang optimize off
        1) { return x; }
    int g() { return 2; }
};
#pragma clang optimize on

struct SNsdmi {
    int x =
#pragma clang optimize off
        1;
    int g() { return x; }
};
#pragma clang optimize on

// 6. Class template: optimize off inside TS::f() affects TS::g().
template<typename T>
struct TS {
    T f() {
#pragma clang optimize off
        return T(1);
    }
    T g() {
        return T(2);
    }
};
#pragma clang optimize on

// 7. #pragma comment(lib, ...) inside member bodies, between members, nested
// classes, and class templates preserves strict lexical order.
struct LibS {
    int f() {
#pragma comment(lib, "inside_f")
        return 1;
    }
#pragma comment(lib, "between_fg")
    int g() {
#pragma comment(lib, "inside_g")
        return 2;
    }
    struct Nested {
        int h() {
#pragma comment(lib, "nested_h")
            return 3;
        }
    };
};
#pragma comment(lib, "after_LibS")

template<typename T>
struct LibT {
    T f() {
#pragma comment(lib, "tmpl_f")
        return T(1);
    }
#pragma comment(lib, "tmpl_between")
    T g() {
#pragma comment(lib, "tmpl_g")
        return T(2);
    }
};
#pragma comment(lib, "after_LibT")

int use_all() {
    S1 s1;
    S2 s2;
    S3 s3;
    Outer o;
    Outer::Inner oi;
    SDef sd;
    SNsdmi sn;
    TS<int> ts;
    LibS ls;
    LibS::Nested ln;
    return s1.f() + s1.g() + s2.f() + s2.g() + s3.f() + s3.g()
         + o.a() + oi.b() + o.c() + sd.f() + sd.g() + sn.g()
         + ts.f() + ts.g() + ls.f() + ls.g() + ln.h();
}
