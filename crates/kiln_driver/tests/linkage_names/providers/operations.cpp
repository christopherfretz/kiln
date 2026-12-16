namespace legacy {
struct M {
  M(const M&);
  M(M&&);
  M& operator=(const M&);
  M& operator=(M&&);
};
struct Bad { union { M a; int b; }; };
struct Good { struct { M a; int b; }; };
}
