.PHONY: test check linux win7

test:
	cargo test --no-default-features

check:
	sh scripts/check-core.sh

linux:
	sh scripts/build-linux.sh $(FIRMWARE)

win7:
	sh scripts/build-win7.sh $(FIRMWARE)
