struct S { unsigned x = 0; int y = 5; };
int g() { return []<S V>() { return 1; }.template operator()<S{}>(); }
