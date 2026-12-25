# A profile and the report IntuiCAM writes for it

- `showcase.json`, `showcase_side_2.json`: written by `profile.py`. The showcase shaft of
  `../steps` with made-up diameters, some of them wrong on purpose, from the front face of the
  drawing and as the part stands in its second set-up. **Not a measurement.**
- `showcase.expected.json`: what IntuiCAM's command line at the pinned commit `35f4c3b` says
  about the first one. The page must say the same about the second one:

  ```sh
  intuicam measurement-report ../steps/showcase_shaft.step --material 42crmo4 \
    --thread M24x1.5 --stock-diameter 36 --ra 0.8 --profile showcase.json \
    --data showcase.expected.json --pdf showcase.pdf
  ```
