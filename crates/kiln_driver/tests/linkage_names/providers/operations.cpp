namespace legacy {
struct M {
  M(const M&);
  M(M&&);
  M& operator=(const M&);
  M& operator=(M&&);
};
struct Bad { union { M a; int b; }; };
struct Good { struct { M a; int b; }; };
static_assert(!__is_constructible(Bad, const Bad&));
static_assert(!__is_constructible(Bad, Bad&&));
static_assert(!__is_assignable(Bad&, const Bad&));
static_assert(!__is_assignable(Bad&, Bad&&));
static_assert(__is_constructible(Good, const Good&));
static_assert(__is_constructible(Good, Good&&));
static_assert(__is_assignable(Good&, const Good&));
static_assert(__is_assignable(Good&, Good&&));
}
