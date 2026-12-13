#include <sysver.h>
#ifdef ALT
#define LIBNS_OPEN_1 namespace shifted {
#define LIBNS_CLOSE_1 }
#else
#define LIBNS_OPEN_1
#define LIBNS_CLOSE_1
#endif
namespace legacy {
void keep1();
SYS_OPEN(1)
void a();
void other();
SYS_CLOSE(1)
}
