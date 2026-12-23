cd $B/wp-5609-probes; export SP=$T/claude-0/-Volumes-AgentWork-the lead/bca2b627-42f3-4d36-8499-27c70fec877e/scratchpad; A=$B/bin/b0-4bfd999da/kiln++ B=$B/bin/main-15068a2d8/kiln++
for p in b0:$A b2:$B; do n=${p%%:*}; c=${p#*:}; 
 python3 incl.py stk/$n-gnu23 3000017 $c -std=c++23 -fsyntax-only units/all-libstdcxx.cpp
 python3 incl.py stk/$n-lcx20 2000003 $c -std=c++20 -stdlib=libc++ -fsyntax-only units/all-libcxx.cpp
 python3 incl.py stk/$n-twide 2000003 $c -std=c++26 -fsyntax-only ../worktrees/wp-5609/bench/frontend/templates_wide.cpp
 python3 incl.py stk/$n-rmangle 500009 $c -std=c++26 -S -emit-llvm -o /dev/null -freflection ../worktrees/wp-5609/bench/frontend/reflection-mangle.cpp
 python3 incl.py stk/$n-ctors 7000003 $c -std=c++26 -fsyntax-only ../worktrees/wp-5609/bench/overload/ctors.cpp
 python3 incl.py stk/$n-ppheaders 7000003 $c -std=c++26 -E -o /dev/null -stdlib=libc++ ../worktrees/wp-5609/bench/pp/headers.cpp
done
