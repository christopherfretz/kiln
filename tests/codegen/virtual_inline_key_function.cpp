// Itanium C++ ABI §5.2.3 (WP-3951): an out-of-class `inline` definition of a
// class's key function emits the function, vtable, VTT (with virtual bases),
// and RTTI as `linkonce_odr` even when unused. Contrasted with an in-class
// virtual function (not a key function, omitted when unused), an anonymous
// namespace class (internal, omitted when unused), a strong out-of-class key
// function, a template instantiation (no key function), and an explicit
// specialization (keeps a key function).
struct OutInlineUnused {
  virtual void f();
  virtual void g() {}
};
inline void OutInlineUnused::f() {}

struct InClassUnused {
  virtual void f() {}
};

struct OutStrongUnused {
  virtual void f();
};
void OutStrongUnused::f() {}

struct VBase {
  virtual void vb() {}
};
struct DerivedVBase : virtual VBase {
  virtual void f();
};
inline void DerivedVBase::f() {}

struct BaseStrong {
  virtual void b();
};
struct DerivedOutInline : BaseStrong {
  virtual void d();
};
inline void DerivedOutInline::d() {}

template <class T> struct TplOutInline {
  virtual void f();
};
template <class T> inline void TplOutInline<T>::f() {}
template struct TplOutInline<int>;

template <class T> struct TplSpec {
  virtual void f();
};
template <> struct TplSpec<int> {
  virtual void f();
};
inline void TplSpec<int>::f() {}

struct OutInlineDtor {
  virtual ~OutInlineDtor();
};
inline OutInlineDtor::~OutInlineDtor() {}

struct OutInlineDtorVBase : virtual VBase {
  virtual ~OutInlineDtorVBase();
};
inline OutInlineDtorVBase::~OutInlineDtorVBase() {}

struct OutInlineUsed {
  virtual int f();
};
inline int OutInlineUsed::f() { return 42; }
int use_it(OutInlineUsed &u) { return u.f(); }

namespace {
struct AnonOutInline {
  virtual void f();
};
inline void AnonOutInline::f() {}
} // namespace
