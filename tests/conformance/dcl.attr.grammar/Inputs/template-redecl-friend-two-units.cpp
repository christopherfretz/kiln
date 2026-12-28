extern "C" int printf(const char *, ...);
#include "template-redecl-friend-two-units.h"
static S<int> unrelated;
#include "template-redecl-friend-two-units-friend.h"
void other(Holds *h) {
  printf("%d %d %d\n", (int)sizeof(S<short>), (int)__builtin_offsetof(Holds, last), h->last);
}
