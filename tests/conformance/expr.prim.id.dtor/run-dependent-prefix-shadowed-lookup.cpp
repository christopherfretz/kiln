// [basic.lookup.qual.general]/4.2, [temp.dep.type]/1: dependent-prefix
// destructor calls (`p->U::A::~A()`, `p->Base<T>::A::~A()` on a
// non-dependent class pointer) and current-instantiation destructor
// template-id prefix lookup (`p->Wrap::BoxA<int>::~BoxA<int>()`) resolve
// the name after `~` in the prefix rather than falling back to a shadowing
// local or outer alias (WP-4711, WP-1173).
// kiln follows the standard and GCC 16; clang 19/22 reject these forms
// because of the same prefix/qualifier defects noted in WP-1173.
//@ expect: run
//@ strict-diags
//@ oracle: gcc
//@ xfail(clang): clang 19/22 reject dependent-prefix U::A::~A and alias-template destructor prefix lookup (WP-1173, WP-4711)
//@ stdout: dtor=6

extern "C" int printf(const char*, ...);
inline void* operator new(__SIZE_TYPE__, void* p) noexcept { return p; }

int destroyed = 0;

struct Other {
  ~Other() { destroyed += 1000; }
};

struct Impl {
  ~Impl() { ++destroyed; }
};

template <class X>
struct GlobalBox {
  ~GlobalBox() { ++destroyed; }
};

template <class X>
using BoxA = Other;

struct WithImpl {
  using A = Impl;
};

template <class U>
void df_param(typename U::A* p) {
  using A = Other;
  p->U::A::~A();
}

template <class T>
struct Base {
  using A = Impl;
};

template <class T>
void df_base_nondep(Impl* p) {
  using A = Other;
  p->Base<T>::A::~A();
}

template <class T>
struct Wrap {
  template <class X>
  using BoxA = GlobalBox<X>;

  void w_injected(GlobalBox<int>* p) { p->Wrap::BoxA<int>::~BoxA<int>(); }
  void w_spec(GlobalBox<int>* p) { p->Wrap<T>::BoxA<int>::~BoxA<int>(); }
};

template <class T>
void df_param_nondep(Impl* p) {
  using A = Other;
  p->T::A::~A();
}

template <class T>
struct DepObjInjected {
  using D = T;
  void f(T* p) {
    using D = Other;
    p->DepObjInjected::D::~D();
  }
};

int main() {
  alignas(Impl) unsigned char buf[sizeof(Impl)];
  auto fresh = [&]() { return ::new (buf) Impl; };

  df_param<WithImpl>(fresh());
  df_base_nondep<int>(fresh());
  df_param_nondep<WithImpl>(fresh());

  DepObjInjected<Impl> doi;
  doi.f(fresh());

  alignas(GlobalBox<int>) unsigned char bbuf[sizeof(GlobalBox<int>)];
  Wrap<int> w;
  w.w_injected(::new (bbuf) GlobalBox<int>);
  w.w_spec(::new (bbuf) GlobalBox<int>);

  printf("dtor=%d\n", destroyed);
  return 0;
}
