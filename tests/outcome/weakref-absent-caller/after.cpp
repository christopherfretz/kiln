static int ref() __attribute__((weakref("external_call")));
namespace acme {
int run() { return ref ? ref() : 0; }
}
int main() { return acme::run(); }
