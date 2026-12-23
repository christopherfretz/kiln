namespace N { extern const int k; int v=k; static const int c=k; static int s=k; __attribute__((used)) static int u=k; thread_local int t=k; const int k=7; }
int main(){ return N::v+N::c+N::s+N::t; }
