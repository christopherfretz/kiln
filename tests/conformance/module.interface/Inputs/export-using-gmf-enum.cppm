// Global-module-fragment enumerations re-exported through `export using`
// (export-using-gmf-enum-run.cpp, WP-4300).
module;
#include "export-using-gmf-enum.h"
export module egmfenum;
export using ::En;
export using ::fe;
export using ::Sc;
export using ::fsc;
export using ::E;
export using ::fte;
export using ::U;
export using ::En2Td;
export using ::En2Alias;
export namespace N {
  using N::NEn;
}
export using M::MEn;
export using ::IEn;
export using ::Fwd;
export int module_fe(En e) { return fe(e) + 1; }
