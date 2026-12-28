include config.mk

CARGO?=cargo
CARGO_TEST?=$(CARGO)
CARGO_COMMON_FLAGS=-Z build-std=core,alloc,compiler_builtins
CARGOFLAGS?=$(CARGO_COMMON_FLAGS)
CC_WRAPPER?=
RUSTCFLAGS?=
LINKFLAGS?=-lgcc
USE_RUST_LIBM?=
TESTBIN?=
export OBJCOPY?=objcopy

export CARGO_TARGET_DIR?=$(shell pwd)/target
BUILD?=$(CARGO_TARGET_DIR)/$(TARGET)
CARGOFLAGS+=--target=$(TARGET)

# ARMv7 is a custom Redox target, not a built-in rustc triple. Generate its
# target specification before any Cargo target is compiled and make rustc
# discover it by the canonical target triple.
ARMV7_TARGET_SPEC_DEP=
ifeq ($(TARGET),armv7-unknown-redox)
ARMV7_TARGET_SPEC=$(CARGO_TARGET_DIR)/armv7-unknown-redox.json
export RUST_TARGET_PATH=$(CARGO_TARGET_DIR)
CARGOFLAGS+=-Z json-target-spec
# Cargo asks rustc for target-specific metadata before compiling the package.
# RUSTCFLAGS are passed after `--` and therefore do not reach that probe.
# The custom target is unstable, so pass this rustc flag through Cargo's
# target-scoped RUSTFLAGS as well as to the later compile steps.
ifeq ($(findstring unstable-options,$(RUSTFLAGS)),)
export RUSTFLAGS := $(strip $(RUSTFLAGS) -Zunstable-options)
else
export RUSTFLAGS
endif
ARMV7_TARGET_SPEC_DEP=$(ARMV7_TARGET_SPEC)

$(ARMV7_TARGET_SPEC): scripts/armv7-redox-target-spec.sh rust-toolchain.toml
	bash scripts/armv7-redox-target-spec.sh "$@"
endif
EXCEPT_MATH=-not -name "math"
FEATURE_MATH=
ifneq ($(USE_RUST_LIBM),)
FEATURE_MATH=--features math_libm
EXCEPT_MATH=
endif

TARGET_HEADERS?=$(BUILD)/include
export CFLAGS=-I$(TARGET_HEADERS)

PROFILE?=release

HEADERS_UNPARSED=$(shell find src/header -mindepth 1 -maxdepth 1 -type d -not -name "_*" $(EXCEPT_MATH) -printf "%f\n")
HEADERS_DEPS=$(shell find src/header -type f \( -name "cbindgen.toml" -o -name "*.rs" \))
#HEADERS=$(patsubst %,%.h,$(subst _,/,$(HEADERS_UNPARSED)))

SRC=\
	Cargo.* \
	$(shell find src/ redox-rt/src/ ld_so/src/ redox-ioctl/src/ include/ -type f)

BUILTINS_VERSION=0.1.70

.PHONY: all clean fmt install install-libs install-headers install-tests libs headers submodules test

all: | headers libs

headers: $(BUILD)/$(PROFILE)/librelibc.a $(HEADERS_DEPS)
	rm -rf $(TARGET_HEADERS)
	mkdir -p $(TARGET_HEADERS)
	cp -r include/* $(TARGET_HEADERS)
ifeq ($(USE_RUST_LIBM),)
	cp "openlibm/include"/*.h $(TARGET_HEADERS)
	cp "openlibm/src"/*.h $(TARGET_HEADERS)
endif
	@set -e ; \
	for header in $(HEADERS_UNPARSED); do \
		if test -f "src/header/$$header/cbindgen.toml"; then \
			printf "\033[0;36;49mWriting Header $$header\033[0m\n"; \
			out=`echo "$$header" | sed 's/_/\//g'`; \
			out="$(TARGET_HEADERS)/$$out.h"; \
			cat "src/header/$$header/cbindgen.toml" cbindgen.globdefs.toml \
				 | cbindgen "src/header/$$header/mod.rs" --config=/dev/stdin --output "$$out"; \
		fi \
	done; printf "\033[0;36;49mAll headers written\033[0m\n";
	@python3 tests/headers/check_cbindgen_config.py src/header
ifeq ($(TARGET),armv7-unknown-redox)
	@set -e; \
	for header in \
		assert.h arpa/inet.h ctype.h elf.h endian.h err.h getopt.h ifaddrs.h inttypes.h \
		link.h malloc.h netdb.h netinet/in.h pty.h pthread.h semaphore.h \
		shadow.h sgtty.h signal.h spawn.h stdio.h stdlib.h string.h strings.h \
		sys/mman.h sys/select.h sys/shm.h sys/socket.h sys/time.h sys/timerfd.h \
		sys/timeb.h sys/types.h sys/un.h sys/wait.h time.h unistd.h utime.h wchar.h wctype.h; do \
		printf '#include <%s>\nint main(void) { return 0; }\n' "$$header" | \
			$(CC) $(CPPFLAGS) $(CFLAGS) -std=gnu11 \
			-Werror=implicit-function-declaration -Werror=implicit-int \
			-x c -fsyntax-only -; \
	done
	$(CC) $(CPPFLAGS) $(CFLAGS) -std=gnu11 \
		-Werror=implicit-function-declaration -Werror=implicit-int \
		-fsyntax-only tests/headers/armv7-api-contract.c
	@echo "ARMV7_RELIBC_STANDALONE_HEADER_CONTRACT_PASS"
	@echo "Checking generated ARMv7 public C headers with OpenLibm include order"
	$(CC) $(CPPFLAGS) $(CFLAGS) -std=gnu11 -fsyntax-only tests/armv7-public-headers.c
	@echo "ARMV7_RELIBC_PUBLIC_HEADERS_PASS"
endif

clean:
	$(CARGO) clean
	$(MAKE) -C tests clean
	rm -rf sysroot

check:
	$(CARGO) check

fmt:
	./fmt.sh

install-headers: headers libs
	mkdir -pv "$(DESTDIR)/include"
	cp -rv "$(TARGET_HEADERS)"/* "$(DESTDIR)/include"

libs: \
	$(BUILD)/$(PROFILE)/libc.a \
	$(BUILD)/$(PROFILE)/libc.so \
	$(BUILD)/$(PROFILE)/crt0.o \
	$(BUILD)/$(PROFILE)/crti.o \
	$(BUILD)/$(PROFILE)/crtn.o

install-libs: headers libs
	mkdir -pv "$(DESTDIR)/lib"
	cp -v "$(BUILD)/$(PROFILE)/libc.a" "$(DESTDIR)/lib"
	cp -v "$(BUILD)/$(PROFILE)/libc.so" "$(DESTDIR)/lib"
	ln -vnfs libc.so "$(DESTDIR)/lib/libc.so.6"
	ln -vnfs libc.so "$(DESTDIR)/lib/$(LD_SONAME)"
	cp -v "$(BUILD)/$(PROFILE)/crt0.o" "$(DESTDIR)/lib"
	ln -vnfs crt0.o "$(DESTDIR)/lib/crt1.o"
	ln -vnfs crt0.o "$(DESTDIR)/lib/Scrt1.o"
	cp -v "$(BUILD)/$(PROFILE)/crti.o" "$(DESTDIR)/lib"
	cp -v "$(BUILD)/$(PROFILE)/crtn.o" "$(DESTDIR)/lib"
ifeq ($(USE_RUST_LIBM),)
	cp -v "$(BUILD)/openlibm/libopenlibm.a" "$(DESTDIR)/lib/libm.a"
else
	$(AR) -rcs "$(DESTDIR)/lib/libm.a"
endif
	# Empty libraries for dl, pthread, and rt
	$(AR) -rcs "$(DESTDIR)/lib/libdl.a"
	$(AR) -rcs "$(DESTDIR)/lib/libpthread.a"
	$(AR) -rcs "$(DESTDIR)/lib/librt.a"

install-tests: tests
	$(MAKE) -C tests
	mkdir -p "$(DESTDIR)/relibc-tests"
	cp -vr tests/build_$(TARGET)/* "$(DESTDIR)/relibc-tests/"

install: install-headers install-libs

submodules:
	git submodule sync
	git submodule update --init --recursive

sysroot:
	@mkdir -p $@

.PHONY: sysroot/$(TARGET)
sysroot/$(TARGET): | sysroot
	rm -rf $@
	rm -rf $@.partial
	mkdir -p $@.partial
	$(MAKE) install DESTDIR=$(shell pwd)/$@.partial
	mv $@.partial $@
	touch $@

test: sysroot/$(TARGET)
	# TODO: Fix SIGILL when running cargo test
	# $(CARGO_TEST) test
	$(MAKE) -C tests run

test-once: sysroot/$(TARGET)
	$(MAKE) -C tests run-once TESTBIN=$(TESTBIN)


$(BUILD)/$(PROFILE)/libc.so: $(BUILD)/$(PROFILE)/ld_so.o $(BUILD)/$(PROFILE)/libc.a
	# Specifying a dynamic list makes all non-local `STV_DEFAULT`
	# definitions non-preemptible, except for the symbols listed in
	# `dynlst.txt`. So, the symbols defined in `dynlst.txt` may be
	# interposed by other definitions at runtime (either from the
	# executable or some shared library).
	$(CC) -nostdlib \
		-shared \
		-Wl,--gc-sections \
		-Wl,--dynamic-list=dynlst.txt \
		-Wl,-z,pack-relative-relocs \
		-Wl,--sort-common \
		-Wl,--whole-archive $^ -Wl,--no-whole-archive \
		-Wl,-soname,libc.so.6 \
		$(LINKFLAGS) \
		-o $@

$(BUILD)/$(PROFILE)/libc.a: $(BUILD)/$(PROFILE)/librelibc.a $(BUILD)/openlibm/libopenlibm.a
	echo "create $@" > "$@.mri"
	for lib in $^; do\
		echo "addlib $$lib" >> "$@.mri"; \
	done
	echo "save" >> "$@.mri"
	echo "end" >> "$@.mri"
	$(AR) -M < "$@.mri"

# Debug targets

$(BUILD)/debug/librelibc.a: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc $(CARGOFLAGS) $(FEATURE_MATH) -- --emit link=$@ -g -C debug-assertions=no $(RUSTCFLAGS)
	./renamesyms.sh "$@" "$(BUILD)/debug/deps/"
	./stripcore.sh "$@"
	touch $@

$(BUILD)/debug/crt0.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --manifest-path src/crt0/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/debug/crti.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --manifest-path src/crti/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/debug/crtn.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --manifest-path src/crtn/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/debug/ld_so.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --manifest-path ld_so/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort -g -C debug-assertions=no $(RUSTCFLAGS)
	touch $@

# Release targets

$(BUILD)/release/librelibc.a: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --release $(CARGOFLAGS) $(FEATURE_MATH) -- --emit link=$@ $(RUSTCFLAGS)
	@# TODO: Better to only allow a certain whitelisted set of symbols? Perhaps
	@# use some cbindgen hook, specify them manually, or grep for #[unsafe(no_mangle)].
	./renamesyms.sh "$@" "$(BUILD)/release/deps/"
	./stripcore.sh "$@"
	touch $@

$(BUILD)/release/crt0.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --release --manifest-path src/crt0/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/release/crti.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --release --manifest-path src/crti/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/release/crtn.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --release --manifest-path src/crtn/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

$(BUILD)/release/ld_so.o: $(SRC) $(ARMV7_TARGET_SPEC_DEP)
	$(CARGO) rustc --release --manifest-path ld_so/Cargo.toml $(CARGOFLAGS) -- --emit obj=$@ -C panic=abort $(RUSTCFLAGS)
	touch $@

# Other targets

$(BUILD)/openlibm: openlibm patches/openlibm-armv7-binary64.patch
	rm -rf $@ $@.partial
	mkdir -p $(BUILD)
	cp -r $< $@.partial
ifeq ($(TARGET),armv7-unknown-redox)
	patch --directory="$@.partial" --forward --batch -p1 < patches/openlibm-armv7-binary64.patch
endif
	mv $@.partial $@
	touch $@

ifeq ($(USE_RUST_LIBM),)
$(BUILD)/openlibm/libopenlibm.a: $(BUILD)/openlibm headers $(BUILD)/$(PROFILE)/librelibc.a
	$(MAKE) -s AR=$(AR) CC="$(CC_WRAPPER) $(CC)" LD=$(LD) CPPFLAGS="$(CPPFLAGS) -fno-stack-protector -I$(shell pwd)/include -I$(TARGET_HEADERS)" -C $< libopenlibm.a
	./renamesyms.sh "$@" "$(BUILD)/$(PROFILE)/deps/"
else
$(BUILD)/openlibm/libopenlibm.a:
	mkdir -p "$(BUILD)/openlibm"
	$(AR) -rcs "$(BUILD)/openlibm/libopenlibm.a"
endif
