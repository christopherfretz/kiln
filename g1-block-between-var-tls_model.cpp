extern thread_local int v;
void blk() { __attribute__((tls_model("initial-exec"))) extern thread_local int v; }
thread_local int v = 1;
int *use() { return &v; }
