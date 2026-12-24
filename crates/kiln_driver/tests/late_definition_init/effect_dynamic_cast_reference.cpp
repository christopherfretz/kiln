// A failed cast to a reference throws, so r is emitted though unused; one to
// a pointer has no effect.
namespace std {
void (*set_terminate(void (*)()) noexcept)();
}
extern "C" [[noreturn]] void _Exit(int);
struct Handler {
  Handler() {
    std::set_terminate([] { _Exit(7); });
  }
} handler;
struct B {
  virtual ~B() {}
};
struct D : B {};
B b;
static D *p = dynamic_cast<D *>(&b);
static D &r = dynamic_cast<D &>(b);
int main() { return 0; }
