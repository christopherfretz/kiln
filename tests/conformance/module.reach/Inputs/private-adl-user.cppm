module;
#include "private-adl.h"
export module private_adl_user;
import private_adl;
export int from_module() {
  n::S s{7};
  return 1000 * f(s) + 100 * g(s, 0) + (n::a | n::b);
}
