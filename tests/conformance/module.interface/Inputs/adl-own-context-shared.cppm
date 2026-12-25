module;
#include "adl-own-context-shared.h"
export module aocs;
export template <class T> int call(T &x) { return g(x); }
export template <class T> int more(T &x) { return h(x) + t(x) + (x + 1); }
export inline int in() {
  n::S s{};
  n::B<int> b{};
  return call(s) * 100 + more(s) * 10 + call(b);
}
