// [dcl.enum]/6,7: an enumerator's value that uses a pointer to its own
// enumeration needs no size of it. The size is the one of the underlying
// type chosen at the closing brace: 8 or, packed, 1; in a constant
// expression, in emitted code and as a member. WP-5944.
//@ std: c++20
//@ expect: run
//@ skip(gcc): refuses `Rows<M>::v`, an array of the incomplete type
extern "C" int printf(const char *, ...);

template <class T> struct Wide { enum M { X = 1, Y = sizeof(M *), Z = 1LL << 40 }; };
template <class T> struct Small { enum __attribute__((packed)) M { X = 1, Y = sizeof(M *) }; };
template <class T> struct Array { enum M { X = 1, Y = sizeof(M (*)[3]), Z = 1LL << 40 }; };
template <class T> struct Null { enum M { X = 1, Y = (M *)nullptr == nullptr, Z = 1LL << 40 }; };
struct Plain { enum M { X = 1, Y = sizeof(M *), Z = 1LL << 40 }; };
struct PlainSmall { enum __attribute__((packed)) M { X = 1, Y = sizeof(M *) }; };
struct PlainArray { enum M { X = 1, Y = sizeof(M (*)[3]), Z = 1LL << 40 }; };

template <class M> struct Holder { char c; M m; M a[3]; };

template <class M> constexpr long measure(M last) {
  Holder<M> h[2] = {};
  M *p = h[1].a;
  p += 2;
  *p = last;
  M(*rows)[3] = &h[0].a;
  long steps = (p - h[1].a) * 10 + (*rows + 3 - h[0].a);
  return (h[1].a[2] == last) * 1000000 + sizeof(M) * 100000 + sizeof(M[3]) * 1000 +
         sizeof(Holder<M>) * 10 + steps;
}
template <class M> long emitted(volatile long long v) { return measure(M(v)); }

static_assert(sizeof(Wide<int>::M) == 8 && sizeof(Wide<int>::M[3]) == 24);
static_assert(sizeof(Small<int>::M) == 1 && alignof(Small<int>::M) == 1);
static_assert(sizeof(Array<int>::M[3]) == 24 && sizeof(Null<int>::M) == 8);
static_assert(sizeof(Plain::M) == 8 && sizeof(PlainSmall::M) == 1 && sizeof(PlainArray::M[3]) == 24);
static_assert(sizeof(Holder<Wide<int>::M>) == 40 && sizeof(Holder<Small<int>::M>) == 5);

template <class M> bool both(long size) {
  constexpr long want = measure(M(1));
  return emitted<M>(1) == want && sizeof(M) == size && want / 100000 % 10 == size;
}

template <class T> constexpr int block_wide() {
  enum M { X = 1, Y = sizeof(M *), Z = 1LL << 40 };
  M a[2] = {Z, X};
  return sizeof(M) + sizeof(a) + (a[0] == Z);
}
template <class T> constexpr int block_small() {
  enum __attribute__((packed)) M { X = 1, Y = sizeof(M *) };
  struct S { M a, b; };
  return sizeof(M) * 10 + sizeof(S);
}
static_assert(block_wide<int>() == 25 && block_small<int>() == 12);

// The size reaches an array of arrays that was formed in the list.
template <class U> struct Rows { static U v[2][3]; };
template <class U> U Rows<U>::v[2][3] = {};
template <class T> struct Nested { enum M { X = 1, Y = &Rows<M>::v != nullptr, Z = 1LL << 40 }; };
using N = Nested<int>::M;
constexpr N *last = &Rows<N>::v[1][2];
constexpr N(*end)[3] = Rows<N>::v + 2;
static_assert(end - Rows<N>::v == 2 && last == &Rows<N>::v[1][2] && last - Rows<N>::v[1] == 2);

// An array type formed in the list has the final alignment, and a pointer
// steps by the final size when no object of the enumeration was used before.
template <class T> struct Aligned { enum __attribute__((packed)) M { X = 1, Y = (M(*)[3])nullptr == nullptr }; };
static_assert(alignof(Aligned<int>::M[3]) == 1);
template <class T> struct Step { enum M { X = 1, Y = (M *)nullptr == nullptr, Z = 1LL << 40 }; };
alignas(8) char bytes[32];
Step<int>::M *step = (Step<int>::M *)bytes + 2;

int main() {
  bool ok = both<Wide<int>::M>(8) && both<Small<int>::M>(1) && both<Array<int>::M>(8) &&
            both<Null<int>::M>(8) && both<Plain::M>(8) && both<PlainSmall::M>(1) &&
            both<PlainArray::M>(8);
  int (*volatile wide)() = block_wide<int>, (*volatile small)() = block_small<int>;
  ok = ok && wide() == 25 && small() == 12;
  static constexpr Holder<Wide<int>::M> h = {1, Wide<int>::Z, {Wide<int>::X, Wide<int>::Z}};
  const volatile Holder<Wide<int>::M> &r = h;
  ok = ok && (r.m >> 40) == 1 && r.a[0] == 1 && (r.a[1] >> 40) == 1 && r.a[2] == 0;
  *last = N::Z;
  ok = ok && (Rows<N>::v[1][2] >> 40) == 1 && Rows<N>::v[1][1] == 0;
  ok = ok && (char *)step - bytes == 16;
  printf("%s\n", ok ? "ok" : "bad");
  return !ok;
}
