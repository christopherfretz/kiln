const void *use[] = {&X<int>::m, &X<int>::n, &X<int>::o, &X<int>::p, &X<int>::q, &v<double>, table};
int reads = k;
int bad = over;
extern "C" void later() __attribute__((weak));
int *to_lost = &lost;
int *to_lost_template = &lost_template<int>;
int *to_kept = &kept;
