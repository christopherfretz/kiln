//@ expect: run
namespace Origin { int select(double); }
namespace Receiver {
  inline namespace I { int select(int); int own(); }
  using Origin::select;
  using I::own;
}
int Receiver::select(int) { return 4; }
int Receiver::own() { return 5; }
int main() { return Receiver::select(0) + Receiver::own() != 9; }
