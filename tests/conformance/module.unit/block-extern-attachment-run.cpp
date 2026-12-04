// [module.unit]/7, [basic.link]/6 (WP-4397): block-scope `extern` variables
// and functions declared before their namespace-scope definitions in a named
// module (primary interface, interface partition, internal partition,
// namespace, exported and non-exported) attach to the named module and link
// cleanly with an importer, while GMF, `extern "C"`, and `extern "C++"` stay
// attached to the global module.
//@ expect: run
//@ std: c++20
//@ module: be_m:part=Inputs/block-extern-part.cppm
//@ module: be_m:impl=Inputs/block-extern-impl.cppm
//@ module: be_m=Inputs/block-extern-m3.cppm
import be_m;

int main() {
  if (use3() != 3 || w != 3) return 1;
  if (use_priv() != 4) return 2;
  if (use_fn() != 6 || fn() != 6) return 3;
  if (use_priv_fn() != 7) return 4;
  if (ns::use_nw() != 8 || ns::nw != 8) return 5;
  if (use_part_exp() != 11 || part_w != 11) return 6;
  if (use_part_mod() != 12) return 7;
  if (use_part_fn() != 13 || part_fn() != 13) return 8;
  // gmf_use() = 5 + 2 = 7, ec_w = 9, ecpp_w = 10, impl_w = 21, impl_fn() = 22 => 69
  if (check_internal_and_gmf() != 69) return 9;
  return 0;
}
