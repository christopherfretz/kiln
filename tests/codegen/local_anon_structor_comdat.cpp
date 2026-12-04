// Codegen IR differential (WP-4263 Stage 2): weak constructors/destructors
// instantiated in an unnamed local class's window use `Ut_` for their own
// symbols and aliases (`C1`/`C2`/`D0`/`D1`/`D2`), while their shared
// `C5`/`D5` comdat group names (like vtables and RTTI) are named late and
// keep `1L`. Verified against both clang 19 and clang 22 on aarch64 and x86_64.

template <class T>
struct S {
    int a;
    __attribute__((weak)) S() : a(1) {}
    __attribute__((weak)) ~S() { a = 0; }
};

template <class T>
int rec() {
    typedef struct {
        int g() {
            struct N {};
            S<N> s;
            return s.a;
        }
    } L;
    L l;
    return l.g();
}

int main() { return rec<int>(); }
