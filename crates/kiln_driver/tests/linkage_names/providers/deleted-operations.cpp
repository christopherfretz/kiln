namespace legacy {
struct M {
  M(const M&);
  M(M&&);
  M& operator=(const M&);
  M& operator=(M&&);
};
struct W { struct { struct { union { M m; int x; }; }; }; };
}
