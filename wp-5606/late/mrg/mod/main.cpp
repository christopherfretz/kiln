import m;
extern "C" int printf(const char*,...);
int main(){ printf("auto %d static %d\n",au(),st()); }
