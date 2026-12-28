module;
#include "private-adl.h"
export module private_adl;
export namespace n {
int f(S);
int g(S, int);
int g(S, long) { return 2; }
int operator|(E, E);
}
module :private;
namespace n {
int f(S s) { return s.v; }
int g(S, int) { return 1; }
int operator|(E, E) { return 40; }
}
