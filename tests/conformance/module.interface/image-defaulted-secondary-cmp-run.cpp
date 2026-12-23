// [class.compare.secondary]/2, [module.interface]: an imported module's
// defaulted `!=` and `<` call the member or non-member `==` and `<=>` their
// `= default` found, as the replayed source does, and under `--bmi-image`
// as the declaration image gives them (WP-5610).
//@ expect: run
//@ std: c++20
//@ module: imgsc=Inputs/img-defaulted-secondary-cmp.cppm
import imgsc;
static_assert(sc::has_ne<sc::friend_member> && sc::has_ne<sc::before> && sc::has_ne<sc::outside> && !sc::has_ne<sc::none>);
int main() {
  sc::friend_member a{1}, b{2};
  if (!(a != b) || sc::who != 1) return 1;
  sc::before c{1}, d{2};
  if (!(c != d) || sc::who != 2) return 2;
  if (!(c < d) || sc::who != 3) return 3;
  sc::outside e{1}, f{2};
  if (!(e != f) || sc::who != 4) return 4;
}
