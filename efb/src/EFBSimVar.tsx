import {
  App,
  AppBootMode,
  AppInstallProps,
  AppSuspendMode,
  AppView,
  AppViewProps,
  Efb,
  RequiredProps,
  TVNode,
} from "@efb/efb-api";
import { FSComponent, VNode } from "@microsoft/msfs-sdk";
import { wasmBridge } from "./bridge";
import { MainPage } from "./Components/MainPage";

import "./EFBSimVar.scss";

declare const BASE_URL: string;

class EFBSimVarView extends AppView<RequiredProps<AppViewProps, "bus">> {
  protected defaultView = "Main";

  protected registerViews(): void {
    this.appViewService.registerPage("Main", () => (
      <MainPage appViewService={this.appViewService} bus={this.props.bus} />
    ));
  }

  public render(): VNode {
    return <div class="simvar-app">{super.render()}</div>;
  }
}

class EFBSimVar extends App {
  public get name(): string {
    return "SimVar Watch";
  }

  public get icon(): string {
    return `${BASE_URL}/Assets/app-icon.svg`;
  }

  public BootMode = AppBootMode.HOT;
  public SuspendMode = AppSuspendMode.SLEEP;

  public async install(_props: AppInstallProps): Promise<void> {
    Efb.loadCss(`${BASE_URL}/EFBSimVar.css`);
    if (typeof (window as any).RegisterCommBusListener !== "function") {
      try {
        await Efb.loadJs("coui://html_ui/JS/Services/CommBus.js");
      } catch {
        try {
          await Efb.loadJs("/JS/Services/CommBus.js");
        } catch {
          // wasmBridge will fall back to RegisterViewListener("JS_LISTENER_COMM_BUS").
        }
      }
    }
    wasmBridge.init();
    return Promise.resolve();
  }

  public get compatibleAircraftModels(): string[] | undefined {
    return undefined;
  }

  public render(): TVNode<EFBSimVarView> {
    return <EFBSimVarView bus={this.bus} />;
  }
}

Efb.use(EFBSimVar);
