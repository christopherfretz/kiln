extern int a[];
int ref(){ const int &r = a[2]; return r; }
long diff(){ const long v = &a[2] - &a[0]; return v; }
int cmp(){ const bool v = &a[2] > &a[0]; return v; }
int a[4] = {0, 0, 7, 0};
int main(){ return ref() * 10 + diff() + cmp(); }
