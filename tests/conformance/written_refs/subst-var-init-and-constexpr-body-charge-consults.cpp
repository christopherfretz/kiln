//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-charge-consults.refs
// WP-4996: VarInit and ConstexprBody fail closed for every non-R2 noexcept
// consult point (new, placement new, conversion function, overloaded binary
// operator, typeid, throw, function pointer, pointer-to-member, default
// argument, aggregate NSDMI, dependent sizeof(W<T>), lambda call, dynamic_cast
// to reference) and for template-instantiation functors.

namespace std {
class type_info {
 public:
  virtual ~type_info();
};
}  // namespace std

void *operator new(decltype(sizeof(0)), void *p) noexcept;

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe(int) noexcept;
void probe(long);

// 1. new
template <class T>
struct NewObj {
  NewObj() noexcept(noexcept(probe(declval<T>())));
};
template <class T>
constexpr bool ce_new() {
  return noexcept(new NewObj<T>());
}
template <class T>
struct use_new : IC<bool, ce_new<T>()> {};
static_assert(!use_new<int>::value);

// 2. placement new
template <class T>
constexpr bool ce_pnew() {
  return noexcept(new (declval<void *>()) NewObj<T>());
}
template <class T>
struct use_pnew : IC<bool, ce_pnew<T>()> {};
static_assert(use_pnew<int>::value);
static_assert(!use_pnew<long>::value);

// 3. conversion function
template <class T>
struct ConvObj {
  operator int() const noexcept(noexcept(probe(declval<T>())));
};
template <class T>
constexpr bool ce_conv() {
  return noexcept(static_cast<int>(declval<ConvObj<T>>()));
}
template <class T>
struct use_conv : IC<bool, ce_conv<T>()> {};
static_assert(use_conv<int>::value);
static_assert(!use_conv<long>::value);

// 4. user-defined binary operator
template <class T>
struct BinObj {
  int operator+(const BinObj &) const noexcept(noexcept(probe(declval<T>())));
};
template <class T>
constexpr bool ce_binop() {
  return noexcept(declval<BinObj<T>>() + declval<BinObj<T>>());
}
template <class T>
struct use_binop : IC<bool, ce_binop<T>()> {};
static_assert(use_binop<int>::value);
static_assert(!use_binop<long>::value);

// 5. typeid
struct Poly {
  virtual ~Poly() = default;
};
template <class T>
constexpr bool ce_typeid() {
  return noexcept(typeid(*declval<T *>()));
}
template <class T>
struct use_typeid : IC<bool, ce_typeid<T>()> {};
constexpr bool v_typeid = use_typeid<Poly>::value;

// 6. throw
template <class T>
constexpr bool ce_throw() {
  return noexcept((throw T{}, 0));
}
template <class T>
struct use_throw : IC<bool, ce_throw<T>()> {};
static_assert(!use_throw<int>::value);

// 7. call through function pointer
template <class Fn>
constexpr bool ce_fnptr() {
  return noexcept(declval<Fn>()());
}
template <class Fn>
struct use_fnptr : IC<bool, ce_fnptr<Fn>()> {};
static_assert(use_fnptr<void (*)() noexcept>::value);
static_assert(!use_fnptr<void (*)()>::value);

// 8. call through pointer to member
struct PmHost {
  void f() noexcept;
  void g();
};
template <class PM>
constexpr bool ce_pm() {
  return noexcept((declval<PmHost &>().*declval<PM>())());
}
template <class PM>
struct use_pm : IC<bool, ce_pm<PM>()> {};
static_assert(use_pm<void (PmHost::*)() noexcept>::value);
static_assert(!use_pm<void (PmHost::*)()>::value);

// 9. default argument
template <class T>
int make_def() noexcept(noexcept(probe(declval<T>())));
template <class T>
void takes_def(int = make_def<T>()) noexcept;
template <class T>
constexpr bool ce_defarg() {
  return noexcept(takes_def<T>());
}
template <class T>
struct use_defarg : IC<bool, ce_defarg<T>()> {};
static_assert(use_defarg<int>::value);
static_assert(!use_defarg<long>::value);

// 10. aggregate with default member initializer
template <class T>
struct AggDmi {
  int x = make_def<T>();
};
template <class T>
constexpr bool ce_agg() {
  return noexcept(AggDmi<T>{});
}
template <class T>
struct use_agg : IC<bool, ce_agg<T>()> {};
static_assert(use_agg<int>::value);
static_assert(!use_agg<long>::value);

// 11. sizeof(W<T>)
template <class T>
struct DepLayout {
  T data[2];
};
template <class T>
struct has_sizeof_rec {
  static constexpr bool value = (sizeof(DepLayout<T>) >= sizeof(int));
};
template <class T>
struct use_sizeof_rec : IC<bool, has_sizeof_rec<T>::value> {};
static_assert(use_sizeof_rec<int>::value);

// 12. lambda call
auto lam = [](int x) noexcept { return x; };
template <class Fn>
constexpr bool ce_call() {
  return noexcept(declval<Fn>()(declval<int>()));
}
template <class Fn>
struct use_call : IC<bool, ce_call<Fn>()> {};
static_assert(use_call<decltype(lam) &>::value);

// 13. dynamic_cast to reference
struct DynBase {
  virtual ~DynBase() = default;
};
struct DynDerived : DynBase {};
template <class Dst>
constexpr bool ce_dyncast() {
  return noexcept(dynamic_cast<Dst &>(declval<DynBase &>()));
}
template <class Dst>
struct use_dyncast : IC<bool, ce_dyncast<Dst>()> {};
static_assert(!use_dyncast<DynDerived>::value);

// 14. template-instantiation functors (dependent noexcept and plain noexcept)
template <class T>
struct TmplDepFn {
  void operator()(int) const noexcept(noexcept(probe(declval<T>())));
};
template <class T>
struct TmplPlainFn {
  void operator()(int) const noexcept;
};
static_assert(use_call<TmplDepFn<int> &>::value);
static_assert(!use_call<TmplDepFn<long> &>::value);
static_assert(use_call<TmplPlainFn<int> &>::value);
