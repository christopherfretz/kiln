static int ref() __attribute__((weakref("_ZN6legacy1fEv")));
namespace legacy {
int run() { return ref ? ref() : 0; }
}
int main() { return legacy::run(); }
