static int value __attribute__((weakref("external_data")));
namespace legacy {
int read() { return &value ? value : 0; }
}
int main() { return legacy::read(); }
