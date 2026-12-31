extern "C" int __pthread_key_create(unsigned int *, void (*)(void *));
extern "C" int pthread_key_create(unsigned int *, void (*)(void *));
static __typeof(pthread_key_create) __gthrw___pthread_key_create
    __attribute__((__weakref__("__pthread_key_create"), __copy__(pthread_key_create)));
static inline int active() { static void *const p = (void *)&__gthrw___pthread_key_create; return p != 0; }
namespace legacy::proj {
struct Item { int v = 1; };
inline int run() { return active() >= 0 ? Item{}.v : 0; }
}
int main() { return legacy::proj::run() == 1 ? 0 : 1; }
