//@ expect: run
//@ pch: Inputs/var-template-late-default-init-pch.h
// WP-5674: [temp.inst]/7: a use in a precompiled header, the definition
// without an initializer after it: `early` and `bound` are used in the
// header, `late` here; `named` is only named, so it is not constructed.
int in_unit() { return M::early<D>.id + M::late<D>.id; }
template <class T> T M::early;
template <class T> T M::late;
template <class T> T M::bound[3];
template <class T> T M::named;
int main() {
  if (in_header() != 14 || in_unit() != 14) return 1;
  if (made != 5 || gone != 0) return 2;
  return size == sizeof(D) ? 0 : 3;
}
