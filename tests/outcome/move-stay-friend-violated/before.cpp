namespace legacy {
struct S {
  friend int get(S) { extern int counter; return counter; }
};
}
int call() { return get(legacy::S{}); }
