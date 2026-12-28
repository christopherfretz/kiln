// Entries of the evaluator's type table that wait for their type (WP-5906,
// spec/reflection.md §3.7), 4,000 of each kind: arrays over classes completed
// later, one array over a class never completed among them; arrays over
// enumerations settled by their own `}`; and class templates whose member
// points to an array of the class. Completing one type rebuilds the entries
// over that type and visits no other (before, each completion visited all that
// waited).
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ oven: steps<=80000
#define X10(M, p) M(p##0) M(p##1) M(p##2) M(p##3) M(p##4) M(p##5) M(p##6) M(p##7) M(p##8) M(p##9)
#define X100(M, p)                                                                                 \
  X10(M, p##0) X10(M, p##1) X10(M, p##2) X10(M, p##3) X10(M, p##4) X10(M, p##5) X10(M, p##6)       \
  X10(M, p##7) X10(M, p##8) X10(M, p##9)
#define X1000(M, p)                                                                                \
  X100(M, p##0) X100(M, p##1) X100(M, p##2) X100(M, p##3) X100(M, p##4) X100(M, p##5)              \
  X100(M, p##6) X100(M, p##7) X100(M, p##8) X100(M, p##9)
#define X4000(M, p) X1000(M, p##0) X1000(M, p##1) X1000(M, p##2) X1000(M, p##3)

struct Never;
constexpr Never (*never)[2] = nullptr;
static_assert(never == nullptr);

#define DECLARE(c) struct c; static_assert((c(*)[3])0 == nullptr);
#define DEFINE(c) struct c { long a; char b; }; static_assert(sizeof(c[3]) == 48);
X4000(DECLARE, C)
X4000(DEFINE, C)

#define ENUM(e) enum e { e##a, e##b = ((e(*)[3])0 == nullptr), e##c = 1LL << 40 }; static_assert(sizeof(e[3]) == 24);
X4000(ENUM, E)

template <int I> struct Tree { Tree (*kids)[2] = nullptr; long hits = I; };
#define TREE(n) static_assert(Tree<1##n>{}.hits == 1##n && sizeof(Tree<1##n>[2]) == 32);
X4000(TREE, )

constexpr Never (*still)[2] = never;
static_assert(still == nullptr);
