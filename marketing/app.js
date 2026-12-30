(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
  const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  const isEnglish = (document.documentElement.lang || "").toLowerCase().startsWith("en");

  /* ------------------------------------------------------------------
     界面文案：中文页与 /en/ 页共用同一份脚本
     ------------------------------------------------------------------ */
  const externalDetailZh = "通过自动发现或手动配置接入，模型与凭据由它自己管理。它不继承 goose 深度补丁，保护范围以保护矩阵为准。";
  const externalDetailEn = "Keeps its own models and credentials. Does not inherit goose deep patches; see the protection matrix.";
  const externalTopZh = "外部后端 · 本机 CLI";
  const externalTopEn = "External backend";

  const ui = isEnglish
    ? {
        openMenuLabel: "Open navigation menu",
        closeMenuLabel: "Close navigation menu",
        backends: {
          goose: {
            top: "Built-in backend",
            name: "goose (built-in)",
            kind: "Bundled backend",
            detail: "Starts with Siduo. Inherits goose deep patches: workspace trust, command policy, output redaction, key brokering.",
            index: "01",
          },
          claude: { top: externalTopEn, name: "Claude Code", kind: "ACP · claude-code", detail: externalDetailEn, index: "02" },
          codex: { top: externalTopEn, name: "Codex", kind: "ACP · codex", detail: externalDetailEn, index: "03" },
          gemini: { top: externalTopEn, name: "Gemini CLI", kind: "ACP · gemini", detail: externalDetailEn, index: "04" },
          kimi: { top: externalTopEn, name: "Kimi Code", kind: "ACP · kimi", detail: externalDetailEn, index: "05" },
          qwen: { top: externalTopEn, name: "Qwen Code", kind: "ACP · qwen-code", detail: externalDetailEn, index: "06" },
          qoder: { top: externalTopEn, name: "Qoder", kind: "ACP · qoder", detail: externalDetailEn, index: "07" },
          codebuddy: { top: externalTopEn, name: "CodeBuddy", kind: "ACP · codebuddy", detail: externalDetailEn, index: "08" },
        },
        commands: {
          status: {
            cmd: "git status",
            verdict: "allow",
            title: "Allow",
            tag: "allow · read-only command",
            desc: "Your user rule sets git status to allow. allow anchors only the command name, so it won't open up other git subcommands; project rules can only tighten, never loosen.",
            actions: false,
          },
          push: {
            cmd: "git push origin main",
            verdict: "prompt",
            title: "Your call",
            tag: "prompt · confirm before push",
            desc: "A sample rule sets git push to prompt. The approval card shows the full arguments; “Always allow” remembers only the safe prefix and never grants the whole shell tool permanently.",
            actions: true,
          },
          rm: {
            cmd: "rm -rf ./build",
            verdict: "forbidden",
            title: "Blocked",
            tag: "forbidden · built-in hard floor",
            desc: "rm is part of the built-in destructive-command floor that user-level allow cannot override. It matches at any token position, even inside find -exec or compound commands.",
            actions: false,
          },
        },
        approveResult: "Allowed once. Only the safe prefix is remembered; shell and interpreter prefixes such as powershell -Command or node -e are never permanently allowed.",
        denyResult: "Denied for this run. Choosing “Always deny” remembers the first three tokens, so interpreter calls can be denied precisely.",
        formation: {
          same: "All three stages use the same backend: it will run, but a different reviewer often catches different blind spots. Each stage still gets its own worktree by default.",
          distinct: "Three different backends, one per stage: each stage gets its own worktree by default, and outputs pass as untrusted quoted blocks. The result page shows status, elapsed time, and tokens for each stage.",
          mixed: "Each stage gets its own worktree by default; outputs pass as untrusted quoted blocks, and the result page shows status, elapsed time, and tokens.",
        },
      }
    : {
        openMenuLabel: "打开导航菜单",
        closeMenuLabel: "关闭导航菜单",
        backends: {
          goose: {
            top: "内置后端 · 开箱即用",
            name: "goose（内置）",
            kind: "预装桌面后端",
            detail: "随司舵启动，继承 goose 深度补丁：工作区信任、命令策略、输出脱敏与密钥代理。",
            index: "01",
          },
          claude: { top: externalTopZh, name: "Claude Code", kind: "ACP 预设 · claude-code", detail: externalDetailZh, index: "02" },
          codex: { top: externalTopZh, name: "Codex", kind: "ACP 预设 · codex", detail: externalDetailZh, index: "03" },
          gemini: { top: externalTopZh, name: "Gemini CLI", kind: "ACP 预设 · gemini", detail: externalDetailZh, index: "04" },
          kimi: { top: externalTopZh, name: "Kimi Code", kind: "ACP 预设 · kimi", detail: externalDetailZh, index: "05" },
          qwen: { top: externalTopZh, name: "Qwen Code", kind: "ACP 预设 · qwen-code", detail: externalDetailZh, index: "06" },
          qoder: { top: externalTopZh, name: "Qoder", kind: "ACP 预设 · qoder", detail: externalDetailZh, index: "07" },
          codebuddy: { top: externalTopZh, name: "CodeBuddy", kind: "ACP 预设 · codebuddy", detail: externalDetailZh, index: "08" },
        },
        commands: {
          status: {
            cmd: "git status",
            verdict: "allow",
            title: "放行",
            tag: "allow · 只读命令",
            desc: "你在用户级规则里把 git status 设为 allow。allow 只锚定命令名，不会顺带放行其他 git 子命令；项目级规则也只能收紧，不能私自放行。",
            actions: false,
          },
          push: {
            cmd: "git push origin main",
            verdict: "prompt",
            title: "等待你确认",
            tag: "prompt · 推送前确认",
            desc: "示例规则把 git push 设为 prompt。审批卡会展示完整参数；点「始终允许」只记住安全前缀，不会把整个 shell 工具永久放行。",
            actions: true,
          },
          rm: {
            cmd: "rm -rf ./build",
            verdict: "forbidden",
            title: "禁止执行",
            tag: "forbidden · 内置硬底线",
            desc: "rm 属于内置破坏性命令底线，用户级 allow 无法覆盖。即使它藏在 find -exec 或复合命令里，也会在任意 token 位置命中。",
            actions: false,
          },
        },
        approveResult: "已允许本次。只记住安全前缀；shell 与解释器前缀（如 powershell -Command、node -e）不会被永久放行。",
        denyResult: "已拒绝本次。若选择「始终拒绝」，会记住命令前 3 个 token，可精确拒绝解释器调用。",
        formation: {
          same: "三个阶段都选了同一个后端：也能运行，但换一个后端审查，往往能看到不同的盲点。仍默认每阶段独立 worktree。",
          distinct: "三个不同后端各自负责一段：默认每阶段独立 worktree，阶段产出以不可信引用块传递，结果页可查看各阶段状态、耗时与 token。",
          mixed: "默认每阶段独立 worktree；阶段产出以不可信引用块传递，结果页可查看各阶段状态、耗时与 token。",
        },
      };

  /* ------------------------------------------------------------------
     导航、滚动进度与当前区块高亮
     ------------------------------------------------------------------ */
  const header = $("#siteHeader");
  const navToggle = $("#navToggle");
  const mobileMenu = $("#mobileMenu");
  const progressBar = $("#progressBar");

  const setMenu = (open) => {
    if (!navToggle || !mobileMenu || !header) return;
    navToggle.setAttribute("aria-expanded", String(open));
    navToggle.setAttribute("aria-label", open ? ui.closeMenuLabel : ui.openMenuLabel);
    mobileMenu.hidden = !open;
    header.classList.toggle("menu-open", open);
    document.body.classList.toggle("nav-open", open);
  };

  if (navToggle && mobileMenu) {
    navToggle.addEventListener("click", () => setMenu(mobileMenu.hidden));
    mobileMenu.addEventListener("click", (event) => {
      if (event.target.closest("a")) setMenu(false);
    });
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && !mobileMenu.hidden) {
        setMenu(false);
        navToggle.focus();
      }
    });
    window.addEventListener("resize", () => {
      const links = $(".nav-links");
      if (!mobileMenu.hidden && links && getComputedStyle(links).display !== "none") setMenu(false);
    });
  }

  const navLinks = $$(".nav-links a[href^='#']");
  const navTargets = navLinks
    .map((link) => ({ link, target: document.getElementById(link.getAttribute("href").slice(1)) }))
    .filter((item) => item.target);

  let scrollTicking = false;
  const updateOnScroll = () => {
    const y = window.scrollY;
    if (header) header.classList.toggle("is-scrolled", y > 24);

    const maxScroll = document.documentElement.scrollHeight - window.innerHeight;
    if (progressBar) {
      progressBar.style.width = `${maxScroll > 0 ? Math.min(100, Math.max(0, (y / maxScroll) * 100)) : 0}%`;
    }

    let current = null;
    for (const item of navTargets) {
      const top = item.target.getBoundingClientRect().top + y - 140;
      if (top <= y) current = item;
    }
    for (const item of navTargets) {
      item.link.classList.toggle("is-active", item === current);
    }
    scrollTicking = false;
  };
  window.addEventListener("scroll", () => {
    if (scrollTicking) return;
    scrollTicking = true;
    window.requestAnimationFrame(updateOnScroll);
  }, { passive: true });
  updateOnScroll();

  /* ------------------------------------------------------------------
     滚动入场
     ------------------------------------------------------------------ */
  const revealItems = $$("[data-reveal]");
  try {
    if (!("IntersectionObserver" in window) || reduceMotion.matches) {
      revealItems.forEach((item) => item.classList.add("is-visible"));
    } else {
      const revealObserver = new IntersectionObserver((entries) => {
        entries.forEach((entry) => {
          if (!entry.isIntersecting) return;
          entry.target.classList.add("is-visible");
          revealObserver.unobserve(entry.target);
        });
      }, { threshold: 0.1, rootMargin: "0px 0px -5% 0px" });
      revealItems.forEach((item) => revealObserver.observe(item));
    }
  } catch (error) {
    revealItems.forEach((item) => item.classList.add("is-visible"));
  }

  /* ------------------------------------------------------------------
     首屏舵轮：节点选择 + 自动巡航
     ------------------------------------------------------------------ */
  const wheelStage = $("#wheelStage");
  const hub = $(".wheel-hub");
  const hubTop = $("#hubTop");
  const hubName = $("#hubName");
  const hubKind = $("#hubKind");
  const hubDetail = $("#hubDetail");
  const hubIndex = $("#hubIndex");
  const backendButtons = $$(".backend-node, #mobilePicks .pick");
  const backends = ui.backends;
  const backendOrder = Object.keys(backends);
  let currentBackend = "goose";
  let autoTimer = null;
  let announceTimer = null;

  const setBackend = (id, options = {}) => {
    const data = backends[id];
    if (!data || !hub) return;
    currentBackend = id;
    if (hubTop) hubTop.textContent = data.top;
    if (hubName) {
      hubName.textContent = data.name;
      if (options.animate && !reduceMotion.matches) {
        hubName.classList.remove("swap");
        void hubName.offsetWidth;
        hubName.classList.add("swap");
      }
    }
    if (hubKind) hubKind.textContent = data.kind;
    if (hubDetail) hubDetail.textContent = data.detail;
    if (hubIndex) hubIndex.textContent = data.index;

    backendButtons.forEach((button) => {
      const active = button.dataset.backend === id;
      button.classList.toggle("is-active", active);
      button.setAttribute("aria-pressed", String(active));
    });

    if (options.announce) {
      hub.setAttribute("aria-live", "polite");
      window.clearTimeout(announceTimer);
      announceTimer = window.setTimeout(() => hub.setAttribute("aria-live", "off"), 1800);
    }
  };

  const stopAuto = () => {
    if (autoTimer !== null) {
      window.clearInterval(autoTimer);
      autoTimer = null;
    }
  };
  const startAuto = () => {
    if (!wheelStage || autoTimer !== null || reduceMotion.matches) return;
    autoTimer = window.setInterval(() => {
      if (document.hidden) return;
      const next = backendOrder[(backendOrder.indexOf(currentBackend) + 1) % backendOrder.length];
      setBackend(next, { animate: true });
    }, 4600);
  };

  if (wheelStage && hub) {
    backendButtons.forEach((button) => {
      button.addEventListener("click", () => {
        stopAuto();
        setBackend(button.dataset.backend, { animate: true, announce: true });
      });
    });
    wheelStage.addEventListener("pointerenter", stopAuto);
    wheelStage.addEventListener("focusin", stopAuto);
    startAuto();
  }

  /* ------------------------------------------------------------------
     命令审批演示
     ------------------------------------------------------------------ */
  const approvalConsole = $("#approvalConsole");
  const approvalCommands = ui.commands;

  if (approvalConsole) {
    const cmdButtons = $$(".cmd-chip", approvalConsole);
    const cmdText = $("#cmdText");
    const verdict = $("#verdict");
    const ruleTag = $("#ruleTag");
    const verdictDesc = $("#verdictDesc");
    const approvalActions = $("#approvalActions");
    const approvalResult = $("#approvalResult");

    const renderCommand = (key) => {
      const item = approvalCommands[key];
      if (!item) return;
      approvalConsole.dataset.verdict = item.verdict;
      if (cmdText) cmdText.textContent = item.cmd;
      if (verdict) verdict.textContent = item.title;
      if (ruleTag) ruleTag.textContent = item.tag;
      if (verdictDesc) verdictDesc.textContent = item.desc;
      if (approvalActions) approvalActions.hidden = !item.actions;
      if (approvalResult) {
        approvalResult.hidden = true;
        approvalResult.textContent = "";
        approvalResult.removeAttribute("data-tone");
      }
      cmdButtons.forEach((button) => {
        const active = button.dataset.cmd === key;
        button.classList.toggle("is-active", active);
        button.setAttribute("aria-pressed", String(active));
      });
    };

    cmdButtons.forEach((button) => {
      button.addEventListener("click", () => renderCommand(button.dataset.cmd));
    });

    const btnApprove = $("#btnApprove");
    const btnDeny = $("#btnDeny");
    if (btnApprove) {
      btnApprove.addEventListener("click", () => {
        if (!approvalActions || !approvalResult) return;
        approvalActions.hidden = true;
        approvalResult.hidden = false;
        approvalResult.dataset.tone = "allow";
        approvalResult.textContent = ui.approveResult;
      });
    }
    if (btnDeny) {
      btnDeny.addEventListener("click", () => {
        if (!approvalActions || !approvalResult) return;
        approvalActions.hidden = true;
        approvalResult.hidden = false;
        approvalResult.dataset.tone = "deny";
        approvalResult.textContent = ui.denyResult;
      });
    }

    renderCommand("status");
  }

  /* ------------------------------------------------------------------
     三阶段编队预览
     ------------------------------------------------------------------ */
  const planSelect = $("#planBackend");
  const execSelect = $("#execBackend");
  const reviewSelect = $("#reviewBackend");
  const routePlan = $("#routePlan");
  const routeExec = $("#routeExec");
  const routeReview = $("#routeReview");
  const formationNote = $("#formationNote");

  const selectedLabel = (select) => {
    const option = select.options[select.selectedIndex];
    return option ? option.textContent : "";
  };

  const updateFormation = () => {
    if (!planSelect || !execSelect || !reviewSelect) return;
    const choices = [planSelect.value, execSelect.value, reviewSelect.value];
    if (routePlan) routePlan.textContent = selectedLabel(planSelect);
    if (routeExec) routeExec.textContent = selectedLabel(execSelect);
    if (routeReview) routeReview.textContent = selectedLabel(reviewSelect);
    if (!formationNote) return;
    const distinct = new Set(choices).size;
    if (distinct === 1) formationNote.textContent = ui.formation.same;
    else if (distinct === 3) formationNote.textContent = ui.formation.distinct;
    else formationNote.textContent = ui.formation.mixed;
  };
  [planSelect, execSelect, reviewSelect].forEach((select) => {
    if (select) select.addEventListener("change", updateFormation);
  });
  updateFormation();

  /* ------------------------------------------------------------------
     协作交付标签页
     ------------------------------------------------------------------ */
  const collabTabs = $$(".tab-btn");
  const collabPanels = $$(".tab-panel");
  const activateTab = (tab, moveFocus = false) => {
    if (!tab) return;
    collabTabs.forEach((item) => {
      const active = item === tab;
      item.classList.toggle("is-active", active);
      item.setAttribute("aria-selected", String(active));
      item.tabIndex = active ? 0 : -1;
    });
    collabPanels.forEach((panel) => {
      panel.hidden = panel.getAttribute("aria-labelledby") !== tab.id;
    });
    if (moveFocus) tab.focus();
  };
  collabTabs.forEach((tab, index) => {
    tab.addEventListener("click", () => activateTab(tab));
    tab.addEventListener("keydown", (event) => {
      let nextIndex = index;
      if (event.key === "ArrowRight") nextIndex = (index + 1) % collabTabs.length;
      else if (event.key === "ArrowLeft") nextIndex = (index - 1 + collabTabs.length) % collabTabs.length;
      else if (event.key === "Home") nextIndex = 0;
      else if (event.key === "End") nextIndex = collabTabs.length - 1;
      else return;
      event.preventDefault();
      activateTab(collabTabs[nextIndex], true);
    });
  });

  /* ------------------------------------------------------------------
     FAQ：一次只展开一项
     ------------------------------------------------------------------ */
  const faqTriggers = $$(".faq-trigger");
  faqTriggers.forEach((trigger) => {
    trigger.addEventListener("click", () => {
      const willOpen = trigger.getAttribute("aria-expanded") !== "true";
      faqTriggers.forEach((other) => {
        const panel = document.getElementById(other.getAttribute("aria-controls"));
        const active = other === trigger && willOpen;
        other.setAttribute("aria-expanded", String(active));
        if (panel) panel.hidden = !active;
      });
    });
  });
})();
