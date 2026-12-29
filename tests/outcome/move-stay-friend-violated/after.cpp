namespace acme {
struct S {
  friend int get(S) { extern int counter; return counter; }
};
}
int call() { return get(acme::S{}); }
