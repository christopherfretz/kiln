// `->` on an _Atomic pointer: clang 19 and 22 accept it and load the pointer; `(*p).size` is accepted by kiln too.
struct S { int size; };
S s = {7};
_Atomic(S *) p = &s;
template <class T> int g() { _Atomic(T *) q = &s; return q->size; }
int main() { return p->size + g<S>() - 14; }
