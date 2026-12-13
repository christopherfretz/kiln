#include <sys/cdefs.h>
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define X(a, b) __CONCAT(a, b)
namespace legacy {
void keep1();
X(BEGIN_, VER)
void a();
void other();
X(END_, VER)
}
