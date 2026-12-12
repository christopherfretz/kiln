// Whether a mangled type holds a dependent call (spec/ast.md §18.12.8,
// WP-5114). Reduced from real code: a dependent call through a namespace a
// relocation splits (`outer` moves, `outer::util::conv::other` stays). clang
// uniques structurally equal dependent types per translation unit, so
// respelling a call that a mangled type holds can change another template's
// symbol; a call in a function body is held by none.
// - The five call shapes in `Reader`'s member template bodies, and the
//   bodies, default member initializer and lambda body twins: no `held`
//   (`held_by_mangled_type() == Some(false)`).
// - The twins in a parameter type, a return type (leading and trailing), a
//   template argument, an alias that reaches a signature, a noexcept-specifier,
//   a requires-clause, a generic lambda's return type and a local `decltype`:
//   `held`.
// - Positions not known to be unmangled (a variable template's initializer,
//   a default argument) fail closed: `held`.
//@ std: c++20
//@ args: -fkiln-written-refs
//@ written-refs: dependent-call-held.refs
namespace outer {
enum class order { big, little };
namespace util {
namespace conv {
template <typename V, order E> V load(const void *p) { return *(const V *)p; }
template <typename V> V load(const void *p, order) { return *(const V *)p; }
inline int other() { return 0; }
} // namespace conv
} // namespace util
namespace fmt {
constexpr order Order = order::big;
struct Reader {
  const char *Cur;
  template <class T> int readInt();
  template <class T> int readUInt(T &out);
  template <class T> T readLength();
  template <class T> T readRaw();
  template <class T> bool readExt(T &out);
  int read();
};
} // namespace fmt
} // namespace outer

using namespace outer;
using namespace outer::util;
using namespace fmt;

// The five call shapes, each in a function body: not held.
template <class T> int Reader::readInt() {
  return (int)conv::load<T, Order>(Cur);
}

template <class T> int Reader::readUInt(T &out) {
  out = static_cast<T>(conv::load<T, Order>(Cur));
  return 0;
}

template <class T> T Reader::readLength() {
  T size = conv::load<T, Order>(Cur);
  return size;
}

template <class T> T Reader::readRaw() {
  T raw(conv::load<T, Order>(Cur));
  return raw;
}

template <class T> bool Reader::readExt(T &out) {
  if (conv::load<T>(Cur, Order) == 0)
    return false;
  out = 1;
  return true;
}

int Reader::read() {
  char c = 0;
  return readInt<char>() + readUInt(c) + readLength<char>() + readRaw<char>() +
         readExt(c) + conv::other() + (int)conv::load<char, Order>(Cur);
}

// Held twins and not-held twins of one call, `y::g(T{})`.
namespace y {
template <class T> int g(T) { return 1; }
} // namespace y
template <int N> struct Box {};
struct A {};
int h(A) { return 2; }

// Held: a parameter type, leading and trailing return types, a template
// argument, an alias reaching a signature, a noexcept-specifier, a
// requires-clause.
template <class T> void in_param(T, decltype(y::g(T{})));
template <class T> decltype(y::g(T{})) in_return(T);
template <class T> auto in_trailing(T t) -> decltype(y::g(t));
template <class T> void in_targ(Box<sizeof(y::g(T{}))>);
template <class T> using G = decltype(y::g(T{}));
template <class T> void via_alias(G<T>);
template <class T> void in_noexcept(T) noexcept(noexcept(y::g(T{})));
template <class T>
  requires(sizeof(y::g(T{})) > 0)
void in_requires(T);
// Held, argument-dependent lookup with a dependent argument: a return type.
template <class T> auto adl_sig(T t) -> decltype(h(t));

// Not held: a body, a default member initializer, an argument-dependent call
// in a body, a lambda's body. Held inside the body: a generic lambda's return
// type, a local `decltype`.
template <class T> int in_body(T t) { return y::g(t); }
template <class T> struct Holder {
  int v = y::g(T{});
};
template <class T> int adl_body(T t) { return h(t); }
template <class T> int lambdas(T t) {
  auto f = [](auto x) -> decltype(y::g(x)) { return y::g(x); };
  decltype(y::g(t)) local = 0;
  return f(t) + local;
}

// Fail closed: a variable template's initializer, a default argument.
template <class T> int vt = y::g(T{});
template <class T> int with_default(T t, int n = y::g(T{})) { return n; }

int use() {
  return in_body(0) + Holder<int>{}.v + adl_body(A{}) + lambdas(0) + vt<int> +
         with_default(0);
}

// Held: a lambda's body in a signature's `decltype`, and a local class's
// member function body and default member initializer in such a body (the
// count is sticky through every region inside a mangled type).
template <class T> void lam(decltype([] { return y::g(T{}); }()));
template <class T>
void lc(decltype([] {
  struct L {
    int f() { return y::g(T{}); }
    int k = y::g(T{});
  };
  return 0;
}()));
