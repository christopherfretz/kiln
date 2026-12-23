constexpr int f(); int g=f(); constexpr int f(){return 5;} int h=f(); int main(){return g+h;}
