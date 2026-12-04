export module be_m:part;

export int use_part_exp() {
  extern int part_w;
  return part_w;
}
export int part_w = 11;

export int use_part_mod() {
  extern int part_priv;
  return part_priv;
}
int part_priv = 12;

export int use_part_fn() {
  extern int part_fn();
  return part_fn();
}
export int part_fn() { return 13; }
