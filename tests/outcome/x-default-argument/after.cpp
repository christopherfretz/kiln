int put(int a, int b = 2);
int keep(int a, int b = 1);
int use() { return put(0); }
int twice() { return put(1) + put(2); }
int same() { return keep(0) + keep(1); }
