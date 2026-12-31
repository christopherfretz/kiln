extern "C" int a() asm("external_call");
extern "C" int b() asm("external_call");
static int ref() __attribute__((weakref("external_call")));
namespace legacy {
int run() { return ref ? ref() : 0; }
}
int main() { return legacy::run(); }
