thread_local int ext_const = 40;
int make_ext_dyn() { return 55; }
thread_local int ext_dyn = make_ext_dyn();
