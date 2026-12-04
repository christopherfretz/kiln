module be_m:impl;

int use_impl_var() {
  extern int impl_w;
  return impl_w;
}
int impl_w = 21;

int use_impl_fn() {
  extern int impl_fn();
  return impl_fn();
}
int impl_fn() { return 22; }
