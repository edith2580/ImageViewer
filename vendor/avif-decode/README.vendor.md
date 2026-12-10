# avif-decode (vendored)

- 원본: avif-decode 3.0.0, https://github.com/kornelski/avif-decode, BSD-3-Clause (LICENSE)
- `src/` 는 crates.io 의 3.0.0 과 같다. 명령줄 프로그램(`src/main.rs`, lodepng)은 뺐다.
- 바꾼 것: `Cargo.toml` 에서 x86 에서도 rav1d 를 `default-features = false` 로 써서 nasm 없이 빌드되게 했다.
  nasm 이 있는 빌드(릴리스 CI)에서는 `iv-decode` 의 `avif-asm` 기능으로 어셈블리를 켤 수 있다.
- 원본이 고쳐 이 설정을 고를 수 있게 되면 이 폴더를 지우고 crates.io 판으로 돌아간다.
