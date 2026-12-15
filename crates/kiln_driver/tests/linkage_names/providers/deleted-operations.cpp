namespace legacy {
struct M {
  M(const M&);
  M(M&&);
  M& operator=(const M&);
  M& operator=(M&&);
};
struct W { struct { struct { union { M m; int x; }; }; }; };
static_assert(!__is_constructible(W, const W&));
static_assert(!__is_constructible(W, W&&));
static_assert(!__is_assignable(W&, const W&));
static_assert(!__is_assignable(W&, W&&));
}
