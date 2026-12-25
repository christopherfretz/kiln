#include "k.h"
import m;
inline int g(S &) { return 4; }
template <class T> int later(T &t) { V<T> *volatile q = new V<T>(&t); return q->f(); }
template int later(S &);
int main() { return in() == 4 ? 0 : 1; }
