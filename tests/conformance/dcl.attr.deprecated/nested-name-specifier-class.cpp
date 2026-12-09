// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4995):
// a deprecated class, enumeration, typedef, or type alias named as a
// nested-name-specifier component warns at its `::` (and a class template
// specialization at its template-name), including through dependent
// nested-name-specifiers upon instantiation. Injected-class-names,
// using-declaration shadows, out-of-line definitions of the deprecated
// class's own members, and deprecated contexts suppress the warning.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 168:26 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 186:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 187:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 188:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 189:13 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 190:15 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 191:18 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 192:15 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 193:20 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 193:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 194:21 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 194:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 195:6 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 195:8 warning "'DepM' is deprecated: inner"
//@ diag: 148:12 note "'DepM' has been explicitly marked deprecated here"
//@ diag: 196:15 warning "'DepM' is deprecated: inner"
//@ diag: 148:12 note "'DepM' has been explicitly marked deprecated here"
//@ diag: 196:13 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 197:10 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 201:13 warning "'IncOuter' is deprecated: inc"
//@ diag: 200:10 note "'IncOuter' has been explicitly marked deprecated here"
//@ diag: 204:19 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 205:16 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 207:32 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 208:33 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 209:25 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 210:46 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 211:17 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 220:15 warning "'DepE' is deprecated: en"
//@ diag: 218:8 note "'DepE' has been explicitly marked deprecated here"
//@ diag: 220:17 warning "'ea' is deprecated: en"
//@ diag: 218:8 note "'DepE' has been explicitly marked deprecated here"
//@ diag: 221:18 warning "'DepSE' is deprecated: sen"
//@ diag: 219:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 221:20 warning "'eb' is deprecated: sen"
//@ diag: 219:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 221:1 warning "'DepSE' is deprecated: sen"
//@ diag: 219:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 227:20 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 228:9 warning "'DepAlias' is deprecated: alias"
//@ diag: 225:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 229:6 warning "'DepTd' is deprecated: td"
//@ diag: 226:23 note "'DepTd' has been explicitly marked deprecated here"
//@ diag: 230:11 warning "'AliasToDep' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 231:19 warning "'DepAlias' is deprecated: alias"
//@ diag: 225:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 232:21 warning "'AliasToDep' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 242:3 warning "'NS' is deprecated: ns"
//@ diag: 235:13 note "'NS' has been explicitly marked deprecated here"
//@ diag: 242:6 warning "'A' is deprecated: a"
//@ diag: 236:12 note "'A' has been explicitly marked deprecated here"
//@ diag: 242:9 warning "'B' is deprecated: b"
//@ diag: 237:14 note "'B' has been explicitly marked deprecated here"
//@ diag: 250:1 warning "'CT<double>' is deprecated: prim"
//@ diag: 246:28 note "'CT<double>' has been explicitly marked deprecated here"
//@ diag: 252:1 warning "'CT<long>' is deprecated: spec"
//@ diag: 248:21 note "'CT<long>' has been explicitly marked deprecated here"
//@ diag: 253:1 warning "'CT<int *>' is deprecated: prim"
//@ diag: 246:28 note "'CT<int *>' has been explicitly marked deprecated here"
//@ diag: 260:11 warning "'BoxIn' is deprecated: boxin"
//@ diag: 256:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 261:16 warning "'BoxIn' is deprecated: boxin"
//@ diag: 256:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 262:20 warning "'BoxIn' is deprecated: boxin"
//@ diag: 256:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 274:37 warning "'HIn' is deprecated: hin"
//@ diag: 266:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 291:8 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 300:22 warning "'LocalAlias' is deprecated: lal"
//@ diag: 299:22 note "'LocalAlias' has been explicitly marked deprecated here"
//@ diag: 305:18 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 307:16 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 310:12 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 313:18 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 319:12 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 320:8 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 347:23 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 348:8 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 350:9 warning "'m1' is deprecated"
//@ diag: 347:5 note "'m1' has been explicitly marked deprecated here"
//@ diag: 350:19 warning "'m2' is deprecated"
//@ diag: 348:17 note "'m2' has been explicitly marked deprecated here"
//@ diag: 350:29 warning "'m3' is deprecated"
//@ diag: 349:24 note "'m3' has been explicitly marked deprecated here"
//@ diag: 353:22 warning "'Outer' is deprecated: outer"
//@ diag: 145:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 278:18 warning "'HIn' is deprecated: hin"
//@ diag: 287:22 note "in instantiation of function template specialization 'dep_fn<DepHost>' requested here"
//@ diag: 266:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 279:18 warning "'HIn' is deprecated: hin"
//@ diag: 266:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 280:24 warning "'HTM<int>' is deprecated: htm"
//@ diag: 270:30 note "'HTM<int>' has been explicitly marked deprecated here"
//@ diag: 281:17 warning "'HE' is deprecated: he"
//@ diag: 273:10 note "'HE' has been explicitly marked deprecated here"
//@ diag: 281:19 warning "'ha' is deprecated: he"
//@ diag: 273:10 note "'HE' has been explicitly marked deprecated here"
//@ diag: 282:18 warning "'HAl' is deprecated: hal"
//@ diag: 274:15 note "'HAl' has been explicitly marked deprecated here"
//@ diag: 284:5 warning "'HIn' is deprecated: hin"
//@ diag: 266:12 note "'HIn' has been explicitly marked deprecated here"
struct [[deprecated("outer")]] Outer {
  template<class T> struct In {};
  struct M { M() {} };
  struct [[deprecated("inner")]] DepM {};
  struct Inner {
    struct Leaf;
    static void g();
  };
  using A = int;
  static int x;
  static void f();
  enum E { e };
  enum class SE { se };
  Outer();
  ~Outer();
  operator int();
  struct OutM;
  template<class T> struct OutIn;
  template<class T> static void out_tf();
  M m_in_outer;
  Outer::M om_in_outer;
  void mem() { Outer::M local; (void)Outer::x; (void)local; }
  friend void fr1(Outer::M);
  friend void fr2(::Outer::M);
};

// Out-of-line definitions of Outer's own members: suppressed.
struct Outer::OutM { Outer::M* p; };
int Outer::x = 0;
void Outer::f() {}
template<class T> struct Outer::OutIn {};
template<class T> void Outer::out_tf() {}
Outer::Outer() {}
Outer::~Outer() {}
Outer::operator int() { return 0; }
struct Outer::Inner::Leaf {};
void Outer::Inner::g() {}
template<> struct Outer::In<int> {};
template struct Outer::In<double>;

// Direct uses of Outer as NNS.
Outer::M om;
Outer::In<char> oi;
Outer::A oa;
struct Outer::M* em;
int g1 = Outer::x;
void g2() { Outer::f(); }
int g3 = Outer::e;
Outer::E g4 = Outer::E::e;
Outer::SE g5 = Outer::SE::se;
Outer::DepM g6;
struct Outer::DepM* g7;
int Outer::* pm = nullptr;

// Incomplete deprecated class in pointer-to-member NNS.
struct [[deprecated("inc")]] IncOuter;
int IncOuter::* pm_inc = nullptr;

// Base specifier, mem-initializer, unevaluated contexts, decltype.
struct Sub : Outer::M {
  Sub() : Outer::M() {}
};
unsigned long sz = sizeof(Outer::M);
unsigned long al = alignof(Outer::M);
bool ne = noexcept(Outer::x);
constexpr bool rq = requires { typename Outer::M; };
struct Holder { Outer o; };
void use_decltype(Holder h) {
  decltype(h.o)::M dm;
  (void)dm;
}

// Enum and scoped enum NNS.
enum [[deprecated("en")]] DepE { ea };
enum class [[deprecated("sen")]] DepSE { eb };
int ev1 = DepE::ea;
DepSE ev2 = DepSE::eb;

// Typedef and alias NNS (deprecated alias, alias to deprecated class).
struct Plain { struct M {}; static int x; };
using DepAlias [[deprecated("alias")]] = Plain;
typedef Plain DepTd [[deprecated("td")]];
using AliasToDep = Outer;
DepAlias::M am1;
DepTd::M am2;
AliasToDep::M am3;
int av1 = DepAlias::x;
int av2 = AliasToDep::x;

// Multi-segment NNS (namespace + nested deprecated classes).
namespace [[deprecated("ns")]] NS {
  struct [[deprecated("a")]] A {
    struct [[deprecated("b")]] B {
      struct C {};
    };
  };
}
NS::A::B::C multi;

// Class template specialization NNS (primary, explicit spec, partial spec)
// and member class of class template specialization.
template<class T> struct [[deprecated("prim")]] CT { struct M {}; };
template<> struct CT<int> { struct M {}; };
template<> struct [[deprecated("spec")]] CT<long> { struct M {}; };
template<class T> struct [[deprecated("part")]] CT<T*> { struct M {}; };
CT<double>::M ct1;
CT<int>::M ct2;
CT<long>::M ct3;
CT<int*>::M ct4;

template<class T> struct Box {
  struct [[deprecated("boxin")]] BoxIn {
    struct Leaf {};
  };
};
Box<int>::BoxIn* bi1;
Box<int>::BoxIn::Leaf bi2;
int Box<int>::BoxIn::* bi3 = nullptr;

// Dependent NNS instantiated in templates (including multiline `::`).
struct DepHost {
  struct [[deprecated("hin")]] HIn {
    struct Leaf {};
    static int y;
  };
  template<class U> struct [[deprecated("htm")]] HTM {
    struct Leaf {};
  };
  enum [[deprecated("he")]] HE { ha };
  using HAl [[deprecated("hal")]] = HIn;
};
template<class T>
void dep_fn() {
  typename T::HIn::Leaf l1;
  int v1 = T::HIn::y;
  typename T::template HTM<int>::Leaf l2;
  int v2 = T::HE::ha;
  typename T::HAl::Leaf l3;
  typename T::HIn
    ::Leaf l4;
  (void)l1; (void)v1; (void)l2; (void)v2; (void)l3; (void)l4;
}
void call_dep_fn() { dep_fn<DepHost>(); }

// Non-dependent NNS inside a template warns once at parse time, not per inst.
template<class T> struct NonDepHolder {
  Outer::M m;
  T t;
};
NonDepHolder<int> ndh1;
NonDepHolder<double> ndh2;

// Deprecated dependent alias in a class template.
template<class T> struct DepAliasBox {
  using LocalAlias [[deprecated("lal")]] = T;
  typename LocalAlias::M m;
};
DepAliasBox<Plain> dab;

// Injected-class-name and using-shadow suppression.
struct Derived : Outer {
  using Outer::M;
  using ::Outer::f;
  void g() {
    Outer::M m1;
    ::Outer::M m2;
    Derived::Outer::M m3;
    this->Outer::f();
    this->::Outer::f();
    (void)m1; (void)m2; (void)m3;
  }
};
void test_injected(Derived d) {
  d.Outer::f();
  d.::Outer::f();
  Outer::Outer::M m4;
  (void)m4;
}
namespace Wrap {
  using ::Outer;
}
Wrap::Outer::M wrapped_m;
template<class T> void dep_injected() {
  typename T::Outer::M m;
  (void)m;
}
void call_dep_injected() { dep_injected<Derived>(); }

// Suppression contexts: deprecated function/struct/decl, alias template, friends.
[[deprecated]] void dep_ctx_fn() {
  Outer::M m;
  int v = Outer::x;
  (void)m; (void)v;
}
struct [[deprecated]] DepCtxStruct {
  Outer::M m;
};
[[deprecated]] Outer::M dep_var;
[[deprecated]] Outer::M dep_ret();
template<class T> using AliasTmplNns = Outer::M;
AliasTmplNns<int> atn;
void block_scope_delay() {
  [[deprecated]] Outer::M m1;
  Outer::M m2 [[deprecated]];
  static Outer::M m3 [[deprecated]];
  (void)m1; (void)m2; (void)m3;
}
struct NonDepFriendHost {
  friend struct Outer::M;
  friend void Outer::f();
  template<class T> friend struct Outer::In;
  template<class T> friend void Outer::out_tf();
};
struct [[deprecated]] DepFriendHost {
  friend struct Outer::M;
  friend void Outer::f();
};
