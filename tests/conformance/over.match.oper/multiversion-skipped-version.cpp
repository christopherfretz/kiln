// [over.match.oper]/3.4 with x86 function multiversioning: only the default
// version is a candidate, and passing over the others leaves the reversed
// candidates as they were (WP-5610). A version declared before the default one
// crashed the compiler; one declared after it swapped the conversions of the
// default version's reversed candidate, which became ambiguous with `Right`.
//@ expect: compile-ok
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ strict-diags
#define DEFAULT __attribute__((target("default")))
#define AVX2 __attribute__((target("avx2")))
struct Right {};
struct First { int v; };
AVX2 bool operator==(const First&, int);
DEFAULT bool operator==(const First&, int);
static_assert(__is_same(decltype(1 == First{}), bool));
static_assert(__is_same(decltype(1 != First{}), bool));
struct FirstMember {
  AVX2 bool operator==(int) const;
  DEFAULT bool operator==(int) const;
};
static_assert(__is_same(decltype(1 == FirstMember{}), bool));
struct Last { int v; };
DEFAULT bool operator==(const Last&, long);
AVX2 bool operator==(const Last&, long);
Right operator==(long, const Last&);
static_assert(__is_same(decltype(1 == Last{}), Right));
struct LastMember {
  DEFAULT bool operator==(long) const;
  AVX2 bool operator==(long) const;
};
Right operator==(long, const LastMember&);
static_assert(__is_same(decltype(1 == LastMember{}), Right));
