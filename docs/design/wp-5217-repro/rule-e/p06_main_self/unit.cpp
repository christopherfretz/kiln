void keep0(); void x2();
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include __FILE__
}
#endif
