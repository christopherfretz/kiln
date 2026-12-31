static int value __attribute__((weakref("external_data")));
namespace acme {
int read() { return &value ? value : 0; }
}
int main() { return acme::read(); }
