// [temp.dep]/1, [class.inhctor.init]/1, [namespace.udecl]/13: an inheriting
// constructor of a concrete specialization or plain class first selected inside
// a template definition is not in a dependent context. Its deferred exception
// specification resolves inside `noexcept(...)` at template definition time,
// and codegen emits its definition when odr-used.
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char*, ...);

struct B {
  const void* v;
  B(const void* x) noexcept : v(x) {}
};

template <class>
struct D : B {
  using B::B;
};

struct PlainD : B {
  using B::B;
};

template <class T>
struct H {
  static_assert(noexcept(D<int>(static_cast<const void*>(nullptr))));
  static_assert(noexcept(PlainD(static_cast<const void*>(nullptr))));
  static constexpr bool k =
      noexcept(D<int>(static_cast<const void*>(nullptr))) &&
      noexcept(PlainD(static_cast<const void*>(nullptr)));
  D<int> d;
  PlainD pd;
  H(const void* p) : d(D<int>(p)), pd(PlainD(p)) {}
};

static_assert(H<int>::k);

int main() {
  int x = 42;
  H<int> h(&x);
  if (h.d.v != &x || h.pd.v != &x) {
    return 1;
  }
  printf("ok\n");
  return 0;
}
