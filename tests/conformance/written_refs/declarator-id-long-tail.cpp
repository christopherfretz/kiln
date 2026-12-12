// Declarator-ids recorded with their declaration, after a long tail
// (spec/ast.md §18.2.1, WP-4973): the parser measures an
// operator-function-id, literal-operator-id or conversion-function-id
// when it finishes it, so a body, parameter list, attribute, trailing
// return type, requires-clause, exception specification or template
// argument list longer than the recent-token window (32 tokens) after
// it leaves the entry exact. Each long form follows a short one and
// gets the same entry; one-token names were exact already. A name a
// macro spells keeps the macro convention (§18.2.1).
//@ std: c++26
//@ args: -Wno-deprecated-literal-operator
//@ written-refs: declarator-id-long-tail.refs
#define OPMAC operator+=
#define OPKW operator
#define CONV(t) operator t
namespace legacy { namespace detail {
struct Big { long v; };
struct Aw { bool await_ready(); void await_suspend(void *); void await_resume(); };
template<class T> struct Box { T t; };
Big operator+(const Big &, int); Big operator+(const Big &, long);
Big operator-(const Big &, int); Big operator-(const Big &, long);
Big operator*(const Big &, int); Big operator*(const Big &, long);
Big operator/(const Big &, int); Big operator/(const Big &, long);
Big operator+=(Big &, int); Big operator+=(Big &, long);
Big operator-=(Big &, int); Big operator-=(Big &, long);
Big operator*=(Big &, int); Big operator*=(Big &, long);
Big operator/=(Big &, int); Big operator/=(Big &, long);
bool operator==(const Big &, int); bool operator==(const Big &, long) noexcept;
int operator<=>(const Big &, int); int operator<=>(const Big &, long);
long operator&(const Big &, int); long operator&(const Big &, long);
Aw operator co_await(const Big &); Aw operator co_await(Big &&);
Big operator""_x(unsigned long long); Big operator""_y(unsigned long long);
Big operator""_p(unsigned long long); Big operator""_q(unsigned long long);
template<class T> Big operator<<(const Big &, T) requires (sizeof(T) > 0);
template<class T> Big operator>>(const Big &, T) requires (sizeof(T) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) > 0);
template<class T> Big operator^(const Big &, T);
template<char...> Big operator""_t();
template<class T> T tf(T);
struct C {
  C(); C(int); ~C();
  operator int() const; operator long() const;
  operator const Big *() const; operator const Box<int> *() const;
  operator Box<int>() const; operator Box<long>() const;
  operator long long() const; operator unsigned() const;
  int operator()(int) const; int operator()(long) const;
  int operator()(int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int) const;
  int operator()(short) const; int operator()(char) const;
  int operator[](int) const; int operator[](long) const;
  int operator->*(int) const; int operator->*(long) const;
  C *operator->(); const C *operator->() const;
  static void *operator new[](decltype(sizeof 0)); static void *operator new(decltype(sizeof 0));
  static void operator delete(void *); static void operator delete[](void *);
  int f(int) const; int f(long) const;
  template<class T> int mt(T) const;
};
struct F;
Big operator%(const Big &, const F &); Big operator%(const Big &, F *);
Big operator%(const Big &, F &);
struct F {
  friend Big operator%(const Big &a, const F &) { return a; }
  friend Big operator%(const Big &a, F *) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
  friend Big operator%(const Big &a, F & /*long parameter list*/ ) [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]];
};
} }
namespace legacy {
// Bodies.
detail::Big detail::operator+(const Big &a, int b) { return Big{a.v + b}; }
detail::Big detail::operator+(const Big &a, long b) { long x = a.v; x += 1; x += 1; x += 1; x += 1; x += 1; x += 1; x += 1; x += 1; return Big{x + b}; }
int detail::operator<=>(const Big &a, int b) { return a.v - b; }
int detail::operator<=>(const Big &a, long b) { return int(a.v - b) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
detail::Aw detail::operator co_await(const Big &) { return Aw{}; }
detail::Aw detail::operator co_await(Big &&) { long x = (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; return Aw{}; }
detail::Big detail::operator""_x(unsigned long long n) { return Big{long(n)}; }
detail::Big detail::operator""_y(unsigned long long n) { return Big{long(n) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
detail::Big detail::operator"" _p(unsigned long long n) { return Big{long(n)}; }
detail::Big detail::operator"" _q(unsigned long long n) { return Big{long(n) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
template<char... C> detail::Big detail::operator""_t() { return Big{long(sizeof...(C)) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
// A parameter list, exception specification, trailing return type,
// requires-clause or attributes after the name.
detail::Big detail::operator-(const Big &a, int b) { return Big{a.v - b}; }
detail::Big detail::operator-(const Big &a, decltype(1L+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) b);
bool detail::operator==(const Big &a, int b) { return a.v == b; }
bool detail::operator==(const Big &a, long b) noexcept((1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) > 0) { return a.v == b; }
long detail::operator&(const Big &a, int b) { return a.v & b; }
auto detail::operator&(const Big &a, long b) -> decltype(1L+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) { return a.v & b; }
template<class T> detail::Big detail::operator<<(const Big &a, T) requires (sizeof(T) > 0) { return a; }
template<class T> detail::Big detail::operator>>(const Big &a, T) requires (sizeof(T) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) > 0) { return a; }
detail::Big detail::operator*(const Big &a, int) { return a; }
detail::Big detail::operator* [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] [[]] (const Big &a, long) { return a; }
detail::Big detail::operator%(const Big &a, F &) { return a; }
// Template-ids: the arguments follow the name.
template<class T> detail::Big detail::operator^(const Big &a, T) { return a; }
template<> detail::Big detail::operator^<int>(const Big &a, int) { return a; }
template<> detail::Big detail::operator^<decltype(1L+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)>(const Big &a, long) { return a; }
template detail::Big detail::operator^<short>(const Big &, short);
template detail::Big detail::operator^<decltype(1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u+1u)>(const Big &, unsigned);
template<> detail::Big detail::operator""_t<'1'>() { return Big{0}; }
template<> detail::Big detail::operator""_t<'1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1'>() { return Big{1}; }
template<> int detail::tf<int>(int a) { return a; }
template<> long detail::tf<long>(long a) { return a + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
// Members.
detail::C::C() {}
detail::C::C(int a) { long x = a + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; }
detail::C::~C() { long x = (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; }
detail::C::operator int() const { return 0; }
detail::C::operator long() const { return (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
detail::C::operator const Big *() const { return nullptr; }
detail::C::operator const Box<int> *() const { long x = (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; return nullptr; }
detail::C::operator Box<int>() const { return {}; }
detail::C::operator Box<long>() const { return {(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
int detail::C::operator()(int a) const { return a; }
int detail::C::operator()(long a) const { return int(a) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
int detail::C::operator()(int a, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int, int) const { return a; }
int detail::C::operator[](int a) const { return a; }
int detail::C::operator[](long a) const { return int(a) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
int detail::C::operator->*(int a) const { return a; }
int detail::C::operator->*(long a) const { return int(a) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
detail::C *detail::C::operator->() { return this; }
const detail::C *detail::C::operator->() const { long x = (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; return this; }
void *detail::C::operator new(decltype(sizeof 0) n) { return ::operator new(n); }
void *detail::C::operator new[](decltype(sizeof 0) n) { return ::operator new(n + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)); }
void detail::C::operator delete[](void *p) { ::operator delete(p); }
void detail::C::operator delete(void *p) { ::operator delete(p); long x = (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); (void)x; }
int detail::C::f(int a) const { return a; }
int detail::C::f(long a) const { return int(a) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
template<class T> int detail::C::mt(T t) const { return int(t) + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
// Comments, line splices and macros in the name.
detail::Big detail:: /*c*/ operator /*c*/ /(const Big &a, int) { return a; }
detail::Big detail:: /*c*/ operator /*c*/ /(const Big &a, long) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
detail::Big detail::operator\
-=(Big &a, int) { return a; }
detail::Big detail::operator\
-=(Big &a, long) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
detail::Big detail::OPMAC(Big &a, int) { return a; }
detail::Big detail::OPMAC(Big &a, long) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
detail::Big detail::OPKW *=(Big &a, int) { return a; }
detail::Big detail::OPKW *=(Big &a, long) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
detail::Big detail::operator /*c*/ /= /*c*/ (Big &a, int) { return a; }
detail::Big detail::operator /*c*/ /= /*c*/ (Big &a, long) { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
int detail::C::operator /**/ ( /**/ )(short a) const { return a; }
int detail::C::operator /**/ ( /**/ )(char a) const { return a + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
detail::C::CONV(long long)() const { return 0; }
detail::C::CONV(unsigned)() const { return (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1); }
}
// The parenthesized and trailing-return rooted spellings.
namespace legacy::detail {
Big operator~(const Big &); Big operator!(const Big &);
Big operator,(const Big &, int); Big operator,(const Big &, long);
}
legacy::detail::Big (::legacy::detail::operator~)(const legacy::detail::Big &a) { return a; }
legacy::detail::Big (::legacy::detail::operator!)(const legacy::detail::Big &a) { return legacy::detail::Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
auto ::legacy::detail::operator,(const Big &a, int) -> Big { return a; }
auto ::legacy::detail::operator,(const Big &a, long) -> Big { return Big{a.v + (1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)}; }
