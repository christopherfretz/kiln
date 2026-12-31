static int ref() __attribute__((weakref("external_call")));
namespace legacy {
int run() { return ref ? ref() : 0; }
}
int main() { return legacy::run(); }
