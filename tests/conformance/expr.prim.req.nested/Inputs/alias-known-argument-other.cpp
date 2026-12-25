// The second unit of ../p1-alias-known-argument-two-units-run.cpp.
template <class T, class U> using Size = char[requires { requires sizeof(T) == 1 && sizeof(U) == 4; } ? 1 : 2];
template <class V> int h(Size<int, V> *, V) { return 2; }
int other() {
  char two[2];
  return h(&two, 1);
}
