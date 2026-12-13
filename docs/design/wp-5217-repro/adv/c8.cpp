#include <cfgplat.h>
#define ID(x) x
#define FIRST(a, b) a
#define SECOND(a, b) b
namespace legacy {
void keep1();
#ifdef ALT
ID(FIRST plat_note (namespace q {, }))
#endif
void a();
void other();
#ifdef ALT
ID(SECOND plat_note ({, }))
#endif
}
